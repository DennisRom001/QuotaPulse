//! Keeps the Claude Code sign-in usable while QuotaPulse runs.
//!
//! Claude Code's access token lives about 8 hours; its refresh token lasts
//! until the sign-in ends (`refreshTokenExpiresAt`, weeks later, set by
//! Anthropic / the organisation). Claude Code renews the access token only
//! when it runs, so a machine left overnight, suspended or rebooted woke up
//! with an expired token, and the card asked to sign in again although the
//! sign-in was still valid.
//!
//! QuotaPulse does not refresh the token itself: refresh tokens rotate (each
//! renewal issues a new one), so two programs renewing on their own would
//! race and one would end the session. Instead it runs `claude auth status
//! --json`, which makes Claude Code renew under its own cross-process lock
//! (`oauth_refresh.lock`: it re-reads the credentials after locking and skips
//! the refresh when another process already did it) and write the new tokens
//! to disk before exiting. That spends no quota. Checked against Claude Code
//! 2.1 on Windows: with `expiresAt` in the past it wrote a new access token
//! valid 8 h and a rotated refresh token, leaving `refreshTokenExpiresAt`
//! unchanged.
//!
//! In QuotaPulse every caller goes through one async lock (single flight),
//! re-checks the credentials once it holds it, and backs off after a failure.

use std::process::Stdio;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use tokio::sync::Mutex;
use tracing::{info, warn};

use super::keychain;
use crate::providers::run_blocking;

/// Renew when the access token has less than this left, so polls never see
/// an expired token while the machine is awake.
pub const RENEW_MARGIN_SECS: u64 = 15 * 60;
/// After a failed attempt, wait this long before running the CLI again.
const FAILURE_BACKOFF: Duration = Duration::from_secs(10 * 60);
/// After a successful attempt that still left the token due (should not
/// happen), do not loop on the CLI.
const SUCCESS_BACKOFF: Duration = Duration::from_secs(60);
const CLI_TIMEOUT: Duration = Duration::from_secs(60);

/// Whether a login should be renewed now: it can be (refresh token present,
/// sign-in not over) and the access token expires within the margin.
pub fn should_renew(has_refresh_token: bool, expires_at: Option<u64>, refresh_expires_at: Option<u64>, now: u64) -> bool {
    has_refresh_token
        && expires_at.is_some_and(|exp| exp <= now + RENEW_MARGIN_SECS)
        && refresh_expires_at.is_none_or(|end| end > now)
}

/// Whether the backoff after the previous attempt is over.
fn backoff_over(last: Option<(Instant, bool)>, now: Instant) -> bool {
    match last {
        None => true,
        Some((at, ok)) => now.duration_since(at) >= if ok { SUCCESS_BACKOFF } else { FAILURE_BACKOFF },
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Claude Code wrote a fresh access token.
    Renewed,
    /// Nothing to do (still fresh, already renewed elsewhere, or not renewable).
    NotNeeded,
    /// A recent attempt failed; waiting before trying again.
    BackingOff,
    Failed(String),
}

/// Time and result of the last CLI run; the lock also makes renewals single-flight.
fn last_attempt() -> &'static Mutex<Option<(Instant, bool)>> {
    static LAST: OnceLock<Mutex<Option<(Instant, bool)>>> = OnceLock::new();
    LAST.get_or_init(|| Mutex::new(None))
}

/// The access token's expiry if the best login on disk needs renewing.
async fn due() -> Option<Option<u64>> {
    let creds = run_blocking(keychain::read_credentials).await.ok().flatten()?;
    creds.needs_renewal().then_some(creds.expires_at)
}

/// Renew the Claude Code login if it is due. Safe to call from anywhere and
/// as often as wanted: concurrent callers wait for one CLI run, and the
/// credentials are re-read after taking the lock.
pub async fn ensure_fresh() -> Outcome {
    if due().await.is_none() {
        return Outcome::NotNeeded;
    }
    let mut last = last_attempt().lock().await;
    // Re-check under the lock: another caller (or Claude Code itself) may
    // have renewed while this one waited.
    let Some(before) = due().await else {
        return Outcome::NotNeeded;
    };
    if !backoff_over(*last, Instant::now()) {
        return Outcome::BackingOff;
    }

    let result = run_cli().await;
    let after = due().await;
    let renewed = match after {
        None => true,
        // Still due, but the expiry moved: it did renew (unusual margin).
        Some(exp) => exp > before,
    };
    *last = Some((Instant::now(), renewed));
    match (renewed, result) {
        (true, _) => {
            info!("[claude] Claude Code renewed the session (access token was due)");
            Outcome::Renewed
        }
        (false, Err(e)) => {
            warn!("[claude] could not renew the Claude Code session: {e}");
            Outcome::Failed(e)
        }
        (false, Ok(())) => {
            let e = "Claude Code no renovó el token (la sesión puede haber terminado)".to_string();
            warn!("[claude] {e}");
            Outcome::Failed(e)
        }
    }
}

/// `claude auth status --json`, in the background with no window.
async fn run_cli() -> Result<(), String> {
    let program = run_blocking(crate::claude_login::claude_program)
        .await?
        .ok_or("no se encontró el comando `claude`")?;
    let mut cmd = crate::claude_login::background_command(&program);
    cmd.args(["auth", "status", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut cmd = tokio::process::Command::from(cmd);
    cmd.kill_on_drop(true);
    let output = tokio::time::timeout(CLI_TIMEOUT, cmd.output())
        .await
        .map_err(|_| "`claude auth status` no respondió a tiempo".to_string())?
        .map_err(|e| format!("no se pudo ejecutar `claude`: {e}"))?;
    parse_status(output.status.success(), &output.stdout, &output.stderr)
}

/// Whether `claude auth status --json` reported a signed-in user.
fn parse_status(success: bool, stdout: &[u8], stderr: &[u8]) -> Result<(), String> {
    let text = String::from_utf8_lossy(stdout);
    let logged_in = serde_json::from_str::<serde_json::Value>(text.trim())
        .ok()
        .and_then(|v| v.get("loggedIn").and_then(serde_json::Value::as_bool));
    match logged_in {
        Some(true) => Ok(()),
        Some(false) => Err("Claude Code no tiene ninguna sesión iniciada".into()),
        None if success => Ok(()),
        None => {
            let err = String::from_utf8_lossy(stderr);
            let last = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("sin detalles");
            Err(format!("`claude auth status` falló: {}", last.trim()))
        }
    }
}

/// Renews the login in the background for as long as the app runs, so it is
/// fresh even with manual refresh or a hidden window. Checks the clock each
/// minute (reading a ~1 KB file), which also catches up right after the
/// machine wakes from sleep or the app starts after a reboot.
pub async fn keep_alive() {
    let mut tick = tokio::time::interval(Duration::from_secs(60));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        let _ = ensure_fresh().await;
    }
}

/// Card hint when the sign-in itself ends within three days (the renewal
/// cannot move that date; only signing in again does).
pub fn session_end_hint(refresh_expires_at: Option<u64>, now: u64) -> Option<String> {
    const WARN_BEFORE: u64 = 3 * 24 * 3600;
    let end = refresh_expires_at?;
    if end <= now || end - now > WARN_BEFORE {
        return None;
    }
    let date = chrono::DateTime::from_timestamp(end as i64, 0)?
        .with_timezone(&chrono::Local)
        .format("%d/%m/%Y %H:%M");
    Some(format!(
        "Tu inicio de sesión en Claude Code termina el {date} (límite fijado al iniciar sesión). \
         Vuelve a iniciar sesión antes para no perder la cuota en vivo."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;

    #[test]
    fn renews_only_when_due_and_still_renewable() {
        // 8 h left: nothing to do.
        assert!(!should_renew(true, Some(NOW + 8 * 3600), Some(NOW + 20 * 86400), NOW));
        // Within the margin or already expired (overnight / after a reboot).
        assert!(should_renew(true, Some(NOW + RENEW_MARGIN_SECS - 1), Some(NOW + 20 * 86400), NOW));
        assert!(should_renew(true, Some(NOW - 12 * 3600), Some(NOW + 20 * 86400), NOW));
        // Older files without the sign-in end still renew.
        assert!(should_renew(true, Some(NOW - 1), None, NOW));
        // No refresh token (setup-token / env) or sign-in over: cannot renew.
        assert!(!should_renew(false, Some(NOW - 1), None, NOW));
        assert!(!should_renew(true, Some(NOW - 1), Some(NOW - 1), NOW));
        // No expiry known: nothing to renew.
        assert!(!should_renew(true, None, None, NOW));
    }

    #[test]
    fn backs_off_after_a_failure_longer_than_after_a_success() {
        let t0 = Instant::now();
        assert!(backoff_over(None, t0));
        assert!(!backoff_over(Some((t0, false)), t0 + Duration::from_secs(5 * 60)));
        assert!(backoff_over(Some((t0, false)), t0 + FAILURE_BACKOFF));
        assert!(!backoff_over(Some((t0, true)), t0 + Duration::from_secs(30)));
        assert!(backoff_over(Some((t0, true)), t0 + SUCCESS_BACKOFF));
    }

    #[test]
    fn reads_the_status_json() {
        assert_eq!(parse_status(true, br#"{"loggedIn":true,"authMethod":"claude.ai"}"#, b""), Ok(()));
        assert!(parse_status(true, br#"{"loggedIn":false}"#, b"").unwrap_err().contains("ninguna sesión"));
        assert_eq!(parse_status(true, b"Logged in", b""), Ok(()));
        let err = parse_status(false, b"", b"warn\nboom\n").unwrap_err();
        assert!(err.ends_with("boom"), "{err}");
    }

    #[test]
    fn warns_only_in_the_last_three_days_of_the_sign_in() {
        assert_eq!(session_end_hint(None, NOW), None);
        assert_eq!(session_end_hint(Some(NOW + 20 * 86400), NOW), None);
        assert_eq!(session_end_hint(Some(NOW - 1), NOW), None);
        let hint = session_end_hint(Some(NOW + 2 * 86400), NOW).unwrap();
        assert!(hint.contains("termina el") && hint.contains("Vuelve a iniciar sesión"));
    }
}
