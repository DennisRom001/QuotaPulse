//! In-app sign-in for the CLIs QuotaPulse reads (Claude Code, Codex CLI).
//!
//! The CLI's own login (`claude auth login`, `codex login`) runs in the
//! background with no console window and its stdin / stdout / stderr piped to
//! QuotaPulse. The CLI still does the whole OAuth flow itself (it opens the
//! browser, exchanges the code and writes its credentials file); QuotaPulse
//! only relays what the user types in the sign-in dialog and reports progress:
//!
//! * `login:started`    — the CLI is running;
//! * `login:url`        — the sign-in URL it printed (in case the browser did
//!                        not open by itself);
//! * `login:needs-code` — Claude may fall back to a code shown by the browser
//!                        (also re-sent with `error` after an invalid code);
//! * `login:success` / `login:error` — the CLI exited.
//!
//! Every payload carries the session id, so events from a cancelled run never
//! reach a newer dialog. Codex never asks for a code: its local callback server
//! finishes the sign-in once the browser returns.
//!
//! What the CLIs do with piped stdio (checked against Claude Code 2.1 and
//! Codex CLI 0.172, end to end on Windows with v1.5.1-rc.1): authorising in
//! the browser normally completes `claude auth login` on its own through the
//! redirect, with no code to paste. As a fallback it also reads `code#state`
//! lines from stdin whether or not it is a terminal: it says "Invalid code…"
//! and keeps waiting on a malformed one, exits 1 with "Login failed: That code
//! wasn't accepted…" on a rejected one, and prints "Login successful." and
//! exits 0 on success. `codex login` prints the URL, waits
//! for the browser on its local callback server and exits 0.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::platform;

/// A CLI login QuotaPulse can run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoginTarget {
    /// Provider id as the frontend names it (`claude`, `codex`).
    pub provider: &'static str,
    /// Executable base name.
    pub cli: &'static str,
    pub args: &'static [&'static str],
    /// Whether the CLI may ask for a code pasted from the browser.
    pub accepts_code: bool,
    pub not_found: &'static str,
}

pub const CLAUDE: LoginTarget = LoginTarget {
    provider: "claude",
    cli: "claude",
    args: &["auth", "login"],
    accepts_code: true,
    not_found: "No se encontró el comando `claude`. Instala Claude Code \
        (https://docs.anthropic.com/claude-code) o añádelo al PATH y vuelve a intentarlo.",
};

pub const CODEX: LoginTarget = LoginTarget {
    provider: "codex",
    cli: "codex",
    args: &["login"],
    accepts_code: false,
    not_found: "No se encontró el comando `codex`. Instálalo con `npm i -g @openai/codex` \
        y vuelve a intentarlo.",
};

fn target_for(provider: &str) -> Option<&'static LoginTarget> {
    [&CLAUDE, &CODEX].into_iter().find(|t| t.provider == provider)
}

/// A sign-in left waiting longer than this is abandoned (the CLI is killed).
const LOGIN_TIMEOUT: Duration = Duration::from_secs(15 * 60);

// ── Pure helpers (unit-tested) ───────────────────────────────────────────────

/// Remove terminal escape sequences: CSI (`ESC [ … final`), OSC (`ESC ] …`
/// up to BEL or `ESC \`, used for hyperlinks) and two-byte escapes.
pub fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            if c != '\r' && (!c.is_control() || c == '\t') {
                out.push(c);
            }
            continue;
        }
        match chars.next() {
            Some('[') => {
                for n in chars.by_ref() {
                    if ('\u{40}'..='\u{7e}').contains(&n) {
                        break;
                    }
                }
            }
            Some(']') => {
                while let Some(n) = chars.next() {
                    if n == '\u{7}' {
                        break;
                    }
                    if n == '\u{1b}' {
                        if chars.peek() == Some(&'\\') {
                            chars.next();
                        }
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// First `https://` URL in a (clean) line, not a loopback one: the sign-in
/// page the CLI asks the user to visit.
pub fn extract_auth_url(line: &str) -> Option<String> {
    let mut rest = line;
    while let Some(start) = rest.find("https://") {
        let tail = &rest[start..];
        let end = tail
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '`'))
            .unwrap_or(tail.len());
        let url = tail[..end].trim_end_matches(['.', ',', ';', ')', ']']);
        let host = url["https://".len()..].split(['/', '?', '#', ':']).next().unwrap_or("");
        if !host.is_empty() && host != "localhost" && !host.starts_with("127.") {
            return Some(url.to_string());
        }
        rest = &tail[end.max(1)..];
    }
    None
}

/// What a line of CLI output means for the dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LineEvent {
    Url(String),
    InvalidCode,
    Success,
    Failed(String),
}

pub fn classify_line(line: &str) -> Option<LineEvent> {
    let line = line.trim();
    if line.is_empty() {
        return None;
    }
    if line.contains("Invalid code") {
        return Some(LineEvent::InvalidCode);
    }
    if line.contains("Login successful") || line.contains("Successfully logged in") {
        return Some(LineEvent::Success);
    }
    if let Some(i) = line.find("Login failed:") {
        return Some(LineEvent::Failed(line[i + "Login failed:".len()..].trim().to_string()));
    }
    if let Some(i) = line.find("Error logging in") {
        return Some(LineEvent::Failed(line[i..].trim().to_string()));
    }
    extract_auth_url(line).map(LineEvent::Url)
}

/// The code as the CLI expects it: whitespace and line breaks removed (copies
/// from a browser often carry a trailing newline or wrap). Claude's code is
/// `code#state`; without both halves the CLI would reject it anyway.
pub fn sanitize_code(target: &LoginTarget, raw: &str) -> Result<String, String> {
    let code: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    if code.is_empty() {
        return Err("Pega el código de autenticación.".into());
    }
    if code.len() > 4096 || code.chars().any(char::is_control) {
        return Err("Eso no parece un código de autenticación.".into());
    }
    if target.provider == CLAUDE.provider {
        let mut parts = code.splitn(2, '#');
        let (left, right) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        if left.is_empty() || right.is_empty() {
            return Err("El código está incompleto: cópialo entero, incluida la parte que sigue a «#».".into());
        }
    }
    Ok(code)
}

/// The message shown when the CLI exits without signing in.
pub fn failure_message(failed: Option<&str>, tail: &[String], code: Option<i32>) -> String {
    let detail = failed
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| tail.iter().rev().find(|l| !l.trim().is_empty()).cloned());
    match (detail, code) {
        // Claude exits on a well-formed code it rejects; a retry starts over
        // with a fresh sign-in page and code.
        (Some(d), _) if d.contains("wasn't accepted") || d.contains("was not accepted") => {
            "El código no fue aceptado: puede estar incompleto, caducado o ser de un intento anterior. \
             Pulsa «Reintentar» para obtener uno nuevo."
                .into()
        }
        (Some(d), _) => format!("No se pudo iniciar sesión: {d}"),
        (None, Some(c)) => format!("No se pudo iniciar sesión (la CLI terminó con el código {c})."),
        (None, None) => "No se pudo iniciar sesión: la CLI se cerró inesperadamente.".into(),
    }
}

#[cfg(any(not(target_os = "windows"), test))]
/// `PATH` for the CLI on macOS / Linux: desktop apps start with a minimal
/// one, and npm shims (`#!/usr/bin/env node`) need `node`.
pub fn child_path(os: platform::Os, home: Option<&Path>, current: Option<&std::ffi::OsStr>) -> std::ffi::OsString {
    let mut dirs: Vec<PathBuf> = platform::extended_path_entries(os)
        .iter()
        .filter_map(|e| match e.strip_prefix("$HOME/") {
            Some(rest) => home.map(|h| h.join(rest)),
            None => Some(PathBuf::from(e)),
        })
        .collect();
    if let Some(cur) = current {
        for d in std::env::split_paths(cur) {
            if !dirs.contains(&d) {
                dirs.push(d);
            }
        }
    }
    std::env::join_paths(dirs).unwrap_or_default()
}

// ── Locating the CLI ─────────────────────────────────────────────────────────

/// Locate a CLI: `PATH`, then the usual install folders for this OS; an npm
/// shim on Windows resolves to the native binary behind it when present.
fn find(target: &LoginTarget) -> Option<PathBuf> {
    platform::find_cli(target.cli).map(|found| native_behind_shim(&found, target.cli).unwrap_or(found))
}

/// npm installs `claude.cmd`, a batch shim that only starts the native
/// `claude.exe` shipped in the package. Running the exe directly drops the
/// batch layer (one process fewer to stop on cancel).
fn native_behind_shim(found: &Path, cli: &str) -> Option<PathBuf> {
    let is_shim = found
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
    if !is_shim || cli != "claude" {
        return None;
    }
    let native = shim_native_path(found.parent()?);
    native.is_file().then_some(native)
}

fn shim_native_path(npm_dir: &Path) -> PathBuf {
    let exe = if cfg!(target_os = "windows") { "claude.exe" } else { "claude" };
    npm_dir
        .join("node_modules")
        .join("@anthropic-ai")
        .join("claude-code")
        .join("bin")
        .join(exe)
}

// ── Session state ────────────────────────────────────────────────────────────

struct Session {
    id: u64,
    target: &'static LoginTarget,
    child: Child,
    stdin: Option<ChildStdin>,
}

/// The sign-in in progress, if any (at most one at a time).
#[derive(Default)]
pub struct LoginState {
    session: Mutex<Option<Session>>,
}

static NEXT_SESSION: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Serialize)]
pub struct LoginStarted {
    pub session: u64,
    pub provider: &'static str,
    pub accepts_code: bool,
}

#[derive(Debug, Clone, Serialize)]
struct LoginEvent {
    session: u64,
    provider: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
}

impl LoginEvent {
    fn new(session: u64, target: &LoginTarget) -> Self {
        Self { session, provider: target.provider, url: None, message: None }
    }
}

/// What the output readers learned, read by the waiter once the CLI exits.
#[derive(Default)]
struct Transcript {
    failed: Option<String>,
    tail: Vec<String>,
}

// ── Commands ─────────────────────────────────────────────────────────────────

/// Start the CLI's sign-in in the background (replacing any sign-in already
/// running) and report progress through `login:*` events.
#[tauri::command]
pub async fn start_login(app: AppHandle, state: State<'_, LoginState>, provider: String) -> Result<LoginStarted, String> {
    let target = target_for(&provider).ok_or_else(|| format!("Proveedor sin inicio de sesión: {provider}"))?;
    let program = find(target).ok_or_else(|| target.not_found.to_string())?;

    let mut guard = state.session.lock().map_err(|_| "Estado de inicio de sesión no disponible.".to_string())?;
    if let Some(mut old) = guard.take() {
        stop_child(&mut old.child);
    }

    tracing::info!("[login] running `{} {}` in the background ({})", target.cli, target.args.join(" "), program.display());
    let mut child = spawn_cli(target, &program).map_err(|e| format!("No se pudo iniciar `{}`: {e}", target.cli))?;
    let id = NEXT_SESSION.fetch_add(1, Ordering::Relaxed);
    let stdin = child.stdin.take();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    *guard = Some(Session { id, target, child, stdin });
    drop(guard);

    let started = LoginStarted { session: id, provider: target.provider, accepts_code: target.accepts_code };
    let _ = app.emit("login:started", &started);

    let transcript = Arc::new(Mutex::new(Transcript::default()));
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let mut readers = 0;
    if let Some(out) = stdout {
        spawn_reader(app.clone(), id, target, out, transcript.clone(), done_tx.clone());
        readers += 1;
    }
    if let Some(err) = stderr {
        spawn_reader(app.clone(), id, target, err, transcript.clone(), done_tx.clone());
        readers += 1;
    }
    drop(done_tx);
    std::thread::spawn(move || wait_for_exit(app, id, target, transcript, done_rx, readers));

    Ok(started)
}

/// Send the code the browser showed to the running CLI (`code + "\n"` on its
/// stdin). The CLI's answer arrives as `login:success`, `login:error` or a
/// new `login:needs-code` with an error.
#[tauri::command]
pub async fn submit_login_code(state: State<'_, LoginState>, code: String) -> Result<(), String> {
    let mut guard = state.session.lock().map_err(|_| "Estado de inicio de sesión no disponible.".to_string())?;
    let session = guard.as_mut().ok_or("No hay ningún inicio de sesión en curso. Vuelve a empezar.")?;
    if !session.target.accepts_code {
        return Err("Este inicio de sesión no pide código: complétalo en el navegador.".into());
    }
    let code = sanitize_code(session.target, &code)?;
    let stdin = session.stdin.as_mut().ok_or("La CLI ya no acepta el código. Vuelve a empezar.")?;
    stdin
        .write_all(format!("{code}\n").as_bytes())
        .and_then(|_| stdin.flush())
        .map_err(|e| format!("No se pudo enviar el código a la CLI: {e}"))
}

/// Stop the sign-in in progress (the dialog was closed). With `session`, only
/// that run is stopped, so a late cancel never kills a newer sign-in. No-op
/// when idle.
#[tauri::command]
pub async fn cancel_login(state: State<'_, LoginState>, session: Option<u64>) -> Result<(), String> {
    stop_session(&state, session);
    Ok(())
}

fn stop_session(state: &LoginState, only: Option<u64>) {
    let taken = state.session.lock().ok().and_then(|mut g| {
        if only.is_some_and(|id| g.as_ref().is_some_and(|s| s.id != id)) {
            None
        } else {
            g.take()
        }
    });
    if let Some(mut session) = taken {
        tracing::info!("[login] cancelled `{}` sign-in", session.target.cli);
        stop_child(&mut session.child);
    }
}

/// Stop any sign-in still running; called before the app quits so no CLI is
/// left behind holding its callback port.
pub fn shutdown(app: &AppHandle) {
    if let Some(state) = app.try_state::<LoginState>() {
        stop_session(&state, None);
    }
}

// ── Process plumbing ─────────────────────────────────────────────────────────

/// A CLI command that runs in the background: no console window, plain-text
/// output, the home folder as working directory and, on macOS / Linux, its own
/// process group and a `PATH` that finds `node`. Shared by the sign-in and by
/// the session renewal (`providers::claude::renew`).
pub(crate) fn background_command(program: &Path) -> Command {
    let mut cmd = Command::new(program);
    // Plain text output: fewer escape sequences to strip.
    cmd.env("NO_COLOR", "1").env("FORCE_COLOR", "0");
    if let Some(home) = dirs::home_dir() {
        cmd.current_dir(home);
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Own process group, so cancelling also stops what an npm shim spawned.
        cmd.process_group(0);
        cmd.env(
            "PATH",
            child_path(platform::Os::current(), dirs::home_dir().as_deref(), std::env::var_os("PATH").as_deref()),
        );
    }

    cmd
}

/// Path to the `claude` CLI (the native binary behind an npm shim when present).
pub(crate) fn claude_program() -> Option<PathBuf> {
    find(&CLAUDE)
}

fn spawn_cli(target: &LoginTarget, program: &Path) -> std::io::Result<Child> {
    let mut cmd = background_command(program);
    cmd.args(target.args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // QuotaPulse is the foreground app (the user just clicked its button);
    // hand that right on so the browser the CLI opens comes to the front.
    #[cfg(target_os = "windows")]
    allow_foreground();
    cmd.spawn()
}

#[cfg(target_os = "windows")]
#[link(name = "user32")]
extern "system" {
    fn AllowSetForegroundWindow(dw_process_id: u32) -> i32;
}

#[cfg(target_os = "windows")]
fn allow_foreground() {
    /// Any process may take the foreground (until the next user input).
    const ASFW_ANY: u32 = u32::MAX;
    // SAFETY: plain Win32 call with a constant argument; no pointers involved.
    unsafe {
        AllowSetForegroundWindow(ASFW_ANY);
    }
}

/// Stop the CLI and whatever it started (an npm shim runs node, which runs the
/// native binary), then reap it.
fn stop_child(child: &mut Child) {
    let pid = child.id();
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(unix)]
    {
        // The child leads its own group (see `spawn_cli`): signal the group.
        let _ = Command::new("kill")
            .args(["-TERM", "--", &format!("-{pid}")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn spawn_reader(
    app: AppHandle,
    id: u64,
    target: &'static LoginTarget,
    stream: impl Read + Send + 'static,
    transcript: Arc<Mutex<Transcript>>,
    done: mpsc::Sender<()>,
) {
    std::thread::spawn(move || {
        let mut sent_url: Option<String> = None;
        for chunk in BufReader::new(stream).split(b'\n') {
            let Ok(chunk) = chunk else { break };
            let line = strip_ansi(&String::from_utf8_lossy(&chunk));
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            if let Ok(mut t) = transcript.lock() {
                t.tail.push(line.to_string());
                if t.tail.len() > 8 {
                    t.tail.remove(0);
                }
            }
            match classify_line(line) {
                Some(LineEvent::Url(url)) if sent_url.as_deref() != Some(url.as_str()) => {
                    sent_url = Some(url.clone());
                    let _ = app.emit("login:url", LoginEvent { url: Some(url.clone()), ..LoginEvent::new(id, target) });
                    if target.accepts_code {
                        let _ = app.emit("login:needs-code", LoginEvent { url: Some(url), ..LoginEvent::new(id, target) });
                    }
                }
                Some(LineEvent::InvalidCode) if target.accepts_code => {
                    let message = "El código no es válido. Cópialo entero desde el navegador y vuelve a pegarlo.";
                    let _ = app.emit(
                        "login:needs-code",
                        LoginEvent { message: Some(message.into()), url: sent_url.clone(), ..LoginEvent::new(id, target) },
                    );
                }
                Some(LineEvent::Failed(msg)) => {
                    if let Ok(mut t) = transcript.lock() {
                        t.failed = Some(msg);
                    }
                }
                _ => {}
            }
        }
        let _ = done.send(());
    });
}

/// Report the CLI's exit (success or error) once, unless the session was
/// cancelled or replaced meanwhile. Kills a sign-in left waiting too long.
fn wait_for_exit(
    app: AppHandle,
    id: u64,
    target: &'static LoginTarget,
    transcript: Arc<Mutex<Transcript>>,
    done: mpsc::Receiver<()>,
    readers: usize,
) {
    let started = Instant::now();
    let status = loop {
        std::thread::sleep(Duration::from_millis(200));
        let Some(state) = app.try_state::<LoginState>() else { return };
        let Ok(mut guard) = state.session.lock() else { return };
        let Some(session) = guard.as_mut().filter(|s| s.id == id) else {
            return; // cancelled or replaced: nothing to report
        };
        match session.child.try_wait() {
            Ok(Some(status)) => {
                *guard = None;
                break Some(status);
            }
            Ok(None) if started.elapsed() > LOGIN_TIMEOUT => {
                if let Some(mut s) = guard.take() {
                    stop_child(&mut s.child);
                }
                drop(guard);
                let message = "El inicio de sesión tardó demasiado y se canceló. Vuelve a intentarlo.";
                let _ = app.emit("login:error", LoginEvent { message: Some(message.into()), ..LoginEvent::new(id, target) });
                return;
            }
            Ok(None) => continue,
            Err(_) => {
                *guard = None;
                break None;
            }
        }
    };

    // Let the readers drain the last lines (bounded: a grandchild could keep
    // a pipe open after the CLI itself exited).
    for _ in 0..readers {
        if done.recv_timeout(Duration::from_secs(2)).is_err() {
            break;
        }
    }

    if status.is_some_and(|s| s.success()) {
        tracing::info!("[login] `{}` sign-in finished", target.cli);
        let _ = app.emit("login:success", LoginEvent::new(id, target));
    } else {
        let (failed, tail) = transcript
            .lock()
            .map(|t| (t.failed.clone(), t.tail.clone()))
            .unwrap_or_default();
        let message = failure_message(failed.as_deref(), &tail, status.and_then(|s| s.code()));
        tracing::warn!("[login] `{}` sign-in failed: {message}", target.cli);
        let _ = app.emit("login:error", LoginEvent { message: Some(message), ..LoginEvent::new(id, target) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_colours_hyperlinks_and_carriage_returns() {
        let osc8 = "If the browser didn't open, visit: \u{1b}]8;;https://claude.ai/oauth/authorize?code=true&state=abc\u{1b}\\https://claude.ai/oauth/authorize?code=true&state=abc\u{1b}]8;;\u{1b}\\\r";
        assert_eq!(
            strip_ansi(osc8),
            "If the browser didn't open, visit: https://claude.ai/oauth/authorize?code=true&state=abc"
        );
        assert_eq!(strip_ansi("\u{1b}[1m\u{1b}[32mLogin successful.\u{1b}[0m"), "Login successful.");
        assert_eq!(strip_ansi("a\u{1b}]0;title\u{7}b"), "ab");
        assert_eq!(strip_ansi("plain\ttext"), "plain\ttext");
    }

    #[test]
    fn finds_the_sign_in_url_but_not_loopback_ones() {
        // Shape printed by Claude Code 2.1 with piped stdio.
        let line = "If the browser didn't open, visit: https://claude.com/cai/oauth/authorize?code=true&client_id=x&redirect_uri=https%3A%2F%2Fplatform.claude.com%2Foauth%2Fcode%2Fcallback&state=s";
        assert!(extract_auth_url(line).is_some_and(|u| u.starts_with("https://claude.com/cai/oauth/authorize?") && u.ends_with("&state=s")));
        assert_eq!(
            extract_auth_url("If the browser didn't open, visit: https://claude.ai/oauth/authorize?x=1&y=2.").as_deref(),
            Some("https://claude.ai/oauth/authorize?x=1&y=2")
        );
        assert_eq!(
            extract_auth_url("Starting local login server on http://localhost:1455.").as_deref(),
            None
        );
        assert_eq!(
            extract_auth_url("callback https://localhost:1455/cb then https://auth.openai.com/oauth/authorize?a=b").as_deref(),
            Some("https://auth.openai.com/oauth/authorize?a=b")
        );
        assert_eq!(extract_auth_url("(see \"https://example.com/x\")").as_deref(), Some("https://example.com/x"));
        assert_eq!(extract_auth_url("https://"), None);
    }

    #[test]
    fn classifies_cli_output() {
        assert_eq!(classify_line("Paste code here if prompted > Login successful."), Some(LineEvent::Success));
        assert_eq!(classify_line("Successfully logged in"), Some(LineEvent::Success));
        assert_eq!(classify_line("Invalid code. Please make sure the full code was copied."), Some(LineEvent::InvalidCode));
        assert_eq!(
            classify_line("Login failed: Request failed with status code 400"),
            Some(LineEvent::Failed("Request failed with status code 400".into()))
        );
        assert_eq!(
            classify_line("https://auth.openai.com/oauth/authorize?client_id=x"),
            Some(LineEvent::Url("https://auth.openai.com/oauth/authorize?client_id=x".into()))
        );
        assert_eq!(classify_line("Opening browser to sign in…"), None);
        assert_eq!(classify_line("   "), None);
    }

    #[test]
    fn codes_lose_whitespace_and_claude_needs_both_halves() {
        assert_eq!(sanitize_code(&CLAUDE, "  abc123#state-xyz \r\n").as_deref(), Ok("abc123#state-xyz"));
        assert_eq!(sanitize_code(&CLAUDE, "abc\n123#st ate").as_deref(), Ok("abc123#state"));
        assert!(sanitize_code(&CLAUDE, "abc123").unwrap_err().contains("incompleto"));
        assert!(sanitize_code(&CLAUDE, "#state").is_err());
        assert!(sanitize_code(&CLAUDE, "abc#").is_err());
        assert!(sanitize_code(&CLAUDE, " \n ").unwrap_err().contains("Pega"));
        assert!(sanitize_code(&CLAUDE, "a\u{0}b#c").is_err());
        assert!(sanitize_code(&CLAUDE, &"x".repeat(5000)).is_err());
        // Codex has no code format of its own to enforce.
        assert_eq!(sanitize_code(&CODEX, " abc ").as_deref(), Ok("abc"));
    }

    #[test]
    fn failure_message_prefers_the_cli_reason() {
        let tail = vec!["Opening browser to sign in…".to_string(), "boom".to_string()];
        assert_eq!(failure_message(Some("timeout"), &tail, Some(1)), "No se pudo iniciar sesión: timeout");
        assert_eq!(failure_message(None, &tail, Some(1)), "No se pudo iniciar sesión: boom");
        assert!(failure_message(None, &[], Some(130)).contains("130"));
        assert!(failure_message(None, &[], None).contains("inesperadamente"));
        // Verbatim from Claude Code 2.1 after a rejected code (it then exits 1).
        let rejected = "That code wasn't accepted. It may be incomplete, expired, already used, or from an earlier sign-in attempt. Sign in again to get a new code.";
        assert!(failure_message(Some(rejected), &[], Some(1)).contains("Reintentar"));
    }

    #[test]
    fn targets_by_provider() {
        assert_eq!(target_for("claude"), Some(&CLAUDE));
        assert_eq!(target_for("codex"), Some(&CODEX));
        assert_eq!(target_for("cursor"), None);
        assert!(CLAUDE.accepts_code && !CODEX.accepts_code);
        assert_eq!(CLAUDE.args, ["auth", "login"]);
        assert_eq!(CODEX.args, ["login"]);
    }

    #[test]
    fn unix_child_path_puts_node_dirs_first_without_duplicates() {
        let home = Path::new("/home/ana");
        let current = std::env::join_paths(["/usr/bin", "/usr/local/bin"]).unwrap();
        let path = child_path(platform::Os::Linux, Some(home), Some(&current));
        let dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
        assert_eq!(dirs[0], PathBuf::from("/home/ana/.local/bin"));
        assert!(dirs.contains(&PathBuf::from("/usr/bin")));
        assert_eq!(dirs.iter().filter(|d| d.as_path() == Path::new("/usr/local/bin")).count(), 1);
        let mac = child_path(platform::Os::MacOs, None, None);
        let mac: Vec<PathBuf> = std::env::split_paths(&mac).collect();
        assert!(mac.contains(&PathBuf::from("/opt/homebrew/bin")));
        assert!(!mac.iter().any(|d| d.to_string_lossy().contains("$HOME")));
    }

    #[test]
    fn npm_shim_resolves_to_the_native_executable() {
        let dir = std::env::temp_dir().join(format!("qp-shim-{}", std::process::id()));
        let shim = dir.join("claude.cmd");
        let native = shim_native_path(&dir);
        std::fs::create_dir_all(native.parent().unwrap()).unwrap();
        std::fs::write(&shim, "@echo off").unwrap();
        // Shim without the native binary next to it: keep the shim.
        assert_eq!(native_behind_shim(&shim, "claude"), None);
        std::fs::write(&native, "").unwrap();
        assert_eq!(native_behind_shim(&shim, "claude"), Some(native.clone()));
        // A native binary found on PATH is used as is; other CLIs are untouched.
        assert_eq!(native_behind_shim(&native, "claude"), None);
        assert_eq!(native_behind_shim(&dir.join("codex.cmd"), "codex"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
