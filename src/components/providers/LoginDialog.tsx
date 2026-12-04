import { FormEvent, SyntheticEvent, useCallback, useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { invoke } from '@tauri-apps/api/core';
import { listen, UnlistenFn } from '@tauri-apps/api/event';
import { openUrl } from '@tauri-apps/plugin-opener';
import { Clipboard, Close, Copy, ExternalLink, Refresh } from '@/components/icons';
import ProviderLogo from '@/components/providers/ProviderLogo';
import { useUsageStore } from '@/stores/usageStore';

export type LoginProvider = 'claude' | 'codex';

type Phase = 'starting' | 'waiting' | 'verifying' | 'success' | 'error';

type LoginEventPayload = { session: number; provider: LoginProvider; url?: string; message?: string };
type LoginStarted = { session: number; provider: LoginProvider; accepts_code: boolean };

const TITLE: Record<LoginProvider, string> = {
  claude: 'Iniciar sesión en Claude',
  codex: 'Iniciar sesión en Codex',
};

const PASTE_KEYS = typeof navigator !== 'undefined' && /Mac/i.test(navigator.userAgent) ? '⌘V' : 'Ctrl+V';

/** Clicks and keys inside the dialog must not reach the card it opened from. */
const stop = (event: SyntheticEvent) => event.stopPropagation();

/**
 * In-app sign-in. The backend runs the CLI's own login (`claude auth login`,
 * `codex login`) with no console window. Normally the CLI's local redirect
 * finishes the sign-in on its own; the manual code field is a folded fallback
 * for setups where that redirect fails. Progress comes from `login:*` events. The CLI writes
 * its own credentials: QuotaPulse never sees a token.
 */
const LoginDialog = ({ provider, onClose }: { provider: LoginProvider; onClose: () => void }) => {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const sessionRef = useRef<number | null>(null);
  const finishedRef = useRef(false);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
  const refreshProvider = useUsageStore((s) => s.refreshProvider);

  const [attempt, setAttempt] = useState(0);
  const [phase, setPhase] = useState<Phase>('starting');
  const [acceptsCode, setAcceptsCode] = useState(provider === 'claude');
  const [url, setUrl] = useState<string>();
  const [code, setCode] = useState('');
  const [codeError, setCodeError] = useState<string>();
  const [failure, setFailure] = useState<string>();
  const [notice, setNotice] = useState<string>();
  // The manual code is a fallback (the CLI's local redirect normally finishes
  // the sign-in on its own), so its form starts folded.
  const [manualOpen, setManualOpen] = useState(false);

  useEffect(() => {
    const dialog = dialogRef.current;
    if (dialog && !dialog.open) dialog.showModal();
  }, []);

  useEffect(() => {
    let disposed = false;
    const unlisteners: UnlistenFn[] = [];
    sessionRef.current = null;
    finishedRef.current = false;
    setPhase('starting');
    setUrl(undefined);
    setCode('');
    setCodeError(undefined);
    setFailure(undefined);
    setNotice(undefined);
    setManualOpen(false);

    // Events of this provider; once the session id is known, only that one.
    const mine = (p: LoginEventPayload) =>
      p.provider === provider && (sessionRef.current === null || p.session === sessionRef.current);
    const on = async (name: string, handle: (p: LoginEventPayload) => void) => {
      const unlisten = await listen<LoginEventPayload>(name, (event) => {
        if (!disposed && mine(event.payload)) handle(event.payload);
      });
      if (disposed) unlisten();
      else unlisteners.push(unlisten);
    };

    (async () => {
      // Listen first: the URL can arrive before `start_login` returns.
      await on('login:url', (p) => p.url && setUrl(p.url));
      await on('login:needs-code', (p) => {
        if (p.url) setUrl(p.url);
        setPhase('waiting');
        if (p.message) {
          setManualOpen(true);
          setCodeError(p.message);
          requestAnimationFrame(() => inputRef.current?.select());
        }
      });
      await on('login:success', () => {
        finishedRef.current = true;
        setPhase('success');
        void refreshProvider(provider).catch(() => undefined);
        window.setTimeout(() => {
          dialogRef.current?.close();
          onCloseRef.current();
        }, 1400);
      });
      await on('login:error', (p) => {
        finishedRef.current = true;
        setFailure(p.message ?? 'No se pudo iniciar sesión.');
        setPhase('error');
      });
      if (disposed) return;
      try {
        const started = await invoke<LoginStarted>('start_login', { provider });
        if (disposed) {
          void invoke('cancel_login', { session: started.session }).catch(() => undefined);
          return;
        }
        sessionRef.current = started.session;
        setAcceptsCode(started.accepts_code);
        setPhase((current) => (current === 'starting' ? 'waiting' : current));
      } catch (error) {
        if (disposed) return;
        finishedRef.current = true;
        setFailure(String(error));
        setPhase('error');
      }
    })();

    return () => {
      disposed = true;
      unlisteners.forEach((unlisten) => unlisten());
      // Closing or retrying stops the CLI this run started (never a newer one).
      const session = sessionRef.current;
      if (session !== null && !finishedRef.current) {
        void invoke('cancel_login', { session }).catch(() => undefined);
      }
    };
  }, [provider, attempt, refreshProvider]);

  useEffect(() => {
    if (phase === 'waiting' && acceptsCode && manualOpen) inputRef.current?.focus();
  }, [phase, acceptsCode, manualOpen]);

  const close = useCallback(() => {
    dialogRef.current?.close();
    onCloseRef.current();
  }, []);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    const clean = code.replace(/\s+/g, '');
    if (!clean || phase !== 'waiting') return;
    setCodeError(undefined);
    setNotice(undefined);
    setPhase('verifying');
    try {
      await invoke('submit_login_code', { code: clean });
    } catch (error) {
      setCodeError(String(error));
      setPhase('waiting');
    }
  };

  const paste = async () => {
    setNotice(undefined);
    try {
      const text = (await navigator.clipboard.readText()).trim();
      if (text) {
        setCode(text);
        setCodeError(undefined);
      } else {
        setNotice('El portapapeles está vacío. Copia el código en el navegador.');
      }
    } catch {
      setNotice(`No se pudo leer el portapapeles: haz clic en el campo y pulsa ${PASTE_KEYS}.`);
    }
    inputRef.current?.focus();
  };

  const openLink = async () => {
    if (!url) return;
    try {
      await openUrl(url);
    } catch {
      setNotice('No se pudo abrir el navegador: copia el enlace y ábrelo a mano.');
    }
  };

  const copyLink = async () => {
    if (!url) return;
    try {
      await navigator.clipboard.writeText(url);
      setNotice('Enlace copiado. Pégalo en tu navegador.');
    } catch {
      setNotice(url);
    }
  };

  const busy = phase === 'verifying';
  const running = phase === 'waiting' || phase === 'verifying';

  return createPortal(
    <dialog
      ref={dialogRef}
      className="qp-login"
      aria-labelledby="qp-login-title"
      onCancel={(event) => {
        event.preventDefault();
        close();
      }}
      onClick={stop}
      onKeyDown={stop}
    >
      <header className="qp-login-head">
        <ProviderLogo provider={provider} size={16} />
        <h2 id="qp-login-title">{TITLE[provider]}</h2>
        <button type="button" className="qp-login-x" aria-label="Cerrar" onClick={close}>
          <Close size={14} />
        </button>
      </header>

      {phase === 'starting' && (
        <p className="qp-login-status" role="status">
          <Refresh size={12} className="spin-icon" />
          Abriendo el navegador…
        </p>
      )}

      {running && acceptsCode && (
        <>
          <p className="qp-login-lead">
            Completa el acceso en el navegador; esta ventana se cerrará sola al terminar.
          </p>
          <p className="qp-login-status" role="status">
            <Refresh size={12} className="spin-icon" />
            {busy ? 'Verificando sesión…' : 'Esperando al navegador…'}
          </p>
          <details
            className="qp-login-manual"
            open={manualOpen}
            onToggle={(event) => setManualOpen(event.currentTarget.open)}
          >
            <summary>¿El navegador te mostró un código manual?</summary>
            <form onSubmit={submit} noValidate>
              <label className="qp-login-lead" htmlFor="qp-login-code">
                Cópialo entero (incluida la parte tras «#») y pégalo aquí:
              </label>
              <input
                ref={inputRef}
                id="qp-login-code"
                className="qp-login-input"
                type="text"
                value={code}
                onChange={(event) => {
                  setCode(event.target.value);
                  if (codeError) setCodeError(undefined);
                }}
                placeholder="codigo#estado"
                autoComplete="off"
                autoCorrect="off"
                autoCapitalize="off"
                spellCheck={false}
                disabled={busy}
                aria-invalid={codeError ? true : undefined}
                aria-describedby={codeError ? 'qp-login-code-error' : undefined}
              />
              {codeError && (
                <p id="qp-login-code-error" className="qp-login-error" role="alert">
                  {codeError}
                </p>
              )}
              <div className="qp-login-actions is-stacked">
                <button type="button" className="qp-btn" onClick={paste} disabled={busy}>
                  <Clipboard size={13} />
                  Pegar desde portapapeles
                </button>
                <button type="submit" className="qp-btn qp-btn-accent" disabled={busy || !code.trim()}>
                  {busy ? (
                    <>
                      <Refresh size={12} className="spin-icon" />
                      Verificando sesión…
                    </>
                  ) : (
                    'Confirmar código'
                  )}
                </button>
              </div>
            </form>
          </details>
          {!manualOpen && (
            <div className="qp-login-actions">
              <button type="button" className="qp-btn" onClick={close}>
                Cancelar
              </button>
            </div>
          )}
        </>
      )}

      {running && !acceptsCode && (
        <>
          <p className="qp-login-lead">
            Se abrió el navegador para iniciar sesión en ChatGPT. Completa el acceso allí; esta ventana se
            cerrará sola al terminar.
          </p>
          <p className="qp-login-status" role="status">
            <Refresh size={12} className="spin-icon" />
            Esperando al navegador…
          </p>
          <div className="qp-login-actions">
            <button type="button" className="qp-btn" onClick={close}>
              Cancelar
            </button>
          </div>
        </>
      )}

      {running && url && (
        <div className="qp-login-link">
          <span>¿No se abrió el navegador?</span>
          <button type="button" onClick={openLink}>
            <ExternalLink size={12} />
            Abrir enlace
          </button>
          <button type="button" onClick={copyLink}>
            <Copy size={12} />
            Copiar enlace
          </button>
        </div>
      )}

      {notice && running && (
        <p className="qp-login-note" role="status">
          {notice}
        </p>
      )}

      {phase === 'success' && (
        <p className="qp-login-status is-live" role="status">
          <span className="qp-login-dot" aria-hidden="true" />
          Sesión iniciada. Actualizando cuotas…
        </p>
      )}

      {phase === 'error' && (
        <>
          <p className="qp-login-error is-block" role="alert">
            {failure}
          </p>
          <div className="qp-login-actions">
            <button type="button" className="qp-btn" onClick={close}>
              Cerrar
            </button>
            <button type="button" className="qp-btn qp-btn-accent" onClick={() => setAttempt((n) => n + 1)}>
              Reintentar
            </button>
          </div>
        </>
      )}
    </dialog>,
    document.body,
  );
};

export default LoginDialog;
