import { ArrowRight, Eye, EyeOff, Globe2 } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import type { FormEvent } from "react";
import { createRoot } from "react-dom/client";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api, errorMessage, isExpired } from "./api";
import type { CloseAction, Preferences, SavedAccount, Session } from "./api";
import { Avatar, Brand } from "./common";
import { DesktopMenus } from "./context-menu";
import { Workspace } from "./workspace";
import { PrivateInvitationWindow } from "./private-chat";
import { WindowControls, WindowClosePrompt, windows } from "./window-chrome";
import "./style.css";

function App() {
  const [preferences, setPreferences] = useState<Preferences>();
  const [settingsError, setSettingsError] = useState("");
  const [session, setSession] = useState<Session>();
  const [notice, setNotice] = useState("");

  useEffect(() => {
    api.preferences().then(setPreferences).catch(error => setSettingsError(errorMessage(error)));
  }, []);
  async function setCloseAction(action: CloseAction) {
    await api.setCloseAction(action);
    setPreferences(current => current && { ...current, close_action: action });
  }
  const signedOut = useCallback((message?: string) => {
    setNotice(message ?? "");
    setSession(undefined);
  }, []);

  return <>
    {windows && !session && <header className="auth-titlebar">
      <div className="window-drag" data-tauri-drag-region /><WindowControls />
    </header>}
    {settingsError ? <main className="boot"><Brand /><p className="inline-error" role="alert">{settingsError}</p></main>
    : !preferences ? <main className="boot"><Brand /><span role="status">Opening Zibblu…</span></main>
    : session ? <Workspace session={session} closeAction={preferences.close_action} setCloseAction={setCloseAction}
      privateQuiet={preferences.private_quiet} setPrivateQuiet={async quiet => {
        await api.setPrivateQuiet(quiet);
        setPreferences(current => current && { ...current, private_quiet: quiet });
      }} signedOut={signedOut} />
    : <SignIn initialServer={preferences.server} officialServer={preferences.official_server}
      initialAccount={preferences.saved_account} notice={notice} signedIn={result => {
      setPreferences(current => current && { ...current, server: result.server, saved_account: undefined });
      setSession(result);
    }} />}
    {windows && <WindowClosePrompt save={setCloseAction} />}
  </>;
}

function SignIn({ initialServer, officialServer, initialAccount, notice, signedIn }: {
  initialServer: string; officialServer: string; initialAccount?: SavedAccount; notice: string; signedIn: (session: Session) => void;
}) {
  const [saved, setSaved] = useState(initialAccount);
  const [useSaved, setUseSaved] = useState(true);
  const [avatarUrl, setAvatarUrl] = useState<string>();
  const [register, setRegister] = useState(false);
  const [server, setServer] = useState(initialServer);
  const [advanced, setAdvanced] = useState(false);
  const [handle, setHandle] = useState("");
  const [password, setPassword] = useState("");
  const [confirmation, setConfirmation] = useState("");
  const savedButton = useRef<HTMLButtonElement>(null);
  const usernameInput = useRef<HTMLInputElement>(null);
  const passwordInput = useRef<HTMLInputElement>(null);
  const confirmationInput = useRef<HTMLInputElement>(null);
  const nextFocus = useRef<"username" | "password">(undefined);
  const [passwordVisible, setPasswordVisible] = useState(false);
  const [checkConfirmation, setCheckConfirmation] = useState(false);
  const [failure, setFailure] = useState(notice);
  const [busy, setBusy] = useState(false);
  const account = useSaved ? saved : undefined;
  const official = server.trim().replace(/\/$/, "") === officialServer;
  const mismatch = register && confirmation !== password;
  const showMismatch = mismatch && checkConfirmation;

  useEffect(() => {
    if (!account?.avatar) return;
    const url = URL.createObjectURL(new Blob([new Uint8Array(account.avatar)], { type: "image/png" }));
    setAvatarUrl(url);
    return () => URL.revokeObjectURL(url);
  }, [account]);

  useEffect(() => {
    if (busy) return;
    if (account) savedButton.current?.focus();
    else if (nextFocus.current) {
      (nextFocus.current === "password" ? passwordInput : usernameInput).current?.focus();
      nextFocus.current = undefined;
    }
  }, [account, busy]);

  function chooseServer(address: string) {
    setServer(address);
    resetPassword();
  }

  function resetPassword() {
    setPassword("");
    setConfirmation("");
    setPasswordVisible(false);
    setCheckConfirmation(false);
    setFailure("");
  }

  async function restore() {
    if (busy || !account) return;
    setBusy(true);
    setFailure("");
    try { signedIn(await api.restoreSession(account)); }
    catch (error) {
      if (isExpired(error)) {
        setSaved(undefined);
        setHandle(account.user.handle);
        nextFocus.current = "password";
      }
      setFailure(errorMessage(error));
    } finally { setBusy(false); }
  }

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (busy) return;
    if (mismatch) {
      setCheckConfirmation(true);
      confirmationInput.current?.focus();
      return;
    }
    setBusy(true);
    setFailure("");
    try {
      signedIn(await api.login(server, handle, password, register));
    } catch (error) {
      setFailure(errorMessage(error));
    } finally {
      setBusy(false);
    }
  }

  return <main className="signin">
    <section className="signin-card surface">
      <div className="signin-head">
        <Brand />
        <div>
          <h1>{account ? "Welcome back" : register ? "Create account" : "Sign in to Zibblu"}</h1>
          <span className="muted">Chat freely. Share privately.</span>
        </div>
      </div>

      {account ? <div className="signin-saved">
        <button className="signin-account" type="button" ref={savedButton} disabled={busy}
          aria-label={`Continue as ${account.user.handle}`} aria-describedby="saved-account-server"
          onClick={() => void restore()}>
          <Avatar name={account.user.handle} large src={avatarUrl} />
          <span className="signin-account-info">
            <strong>{account.user.handle}</strong>
            <small id="saved-account-server">{official ? "Zibblu Online" : account.server}</small>
          </span>
          <ArrowRight size={18} aria-hidden />
        </button>
        {busy && <p className="muted" role="status">Connecting…</p>}
        {failure && <p className="inline-error" role="alert">{failure}</p>}
        <button className="text-button" disabled={busy} onClick={() => {
          nextFocus.current = "username";
          setUseSaved(false);
          setHandle("");
          resetPassword();
        }}>Use another account</button>
      </div> : <>
        <form className="signin-fields" onSubmit={submit}>
          <div className="signin-server">
            <Globe2 size={16} aria-hidden="true" />
            <div>
              <strong>{official ? "Zibblu Online" : "Custom server"}</strong>
              {!official && <span className="muted">{server.trim() || "Enter a server address"}</span>}
            </div>
            <button className="text-button" type="button" disabled={busy} aria-expanded={advanced}
              aria-controls="signin-advanced" onClick={() => setAdvanced(!advanced)}>
              {advanced ? "Done" : "Server"}
            </button>
          </div>
          <div id="signin-advanced" hidden={!advanced}>
            {advanced && <div className="signin-advanced-box">
              <label className="field-label" htmlFor="server">Server URL
                <input id="server" type="url" value={server} disabled={busy}
                  onChange={event => chooseServer(event.target.value)} required />
              </label>
              {!official && <div className="signin-server-help">
                <span className="muted">Accounts and history belong to this server.</span>
                <button className="text-button" type="button" disabled={busy} onClick={() => {
                  chooseServer(officialServer);
                  setAdvanced(false);
                }}>Use Zibblu Online</button>
              </div>}
            </div>}
          </div>
          <label className="field-label" htmlFor="username">Username
            <input id="username" ref={usernameInput} value={handle} onChange={event => setHandle(event.target.value)} required
              autoComplete="username" maxLength={32} placeholder="Enter username" />
          </label>
          <label className="field-label" htmlFor="password">Password
            <div className="password-field">
              <input id="password" ref={passwordInput} data-password type={passwordVisible ? "text" : "password"} value={password}
                onChange={event => setPassword(event.target.value)} required placeholder={register ? "At least 12 characters" : "Enter password"}
                autoComplete={register ? "new-password" : "current-password"} minLength={register ? 12 : undefined}
                maxLength={256} />
              <button className="icon-button" type="button" aria-label={`${passwordVisible ? "Hide" : "Show"} ${register ? "passwords" : "password"}`}
                aria-controls={register ? "password confirm-password" : "password"} onClick={() => setPasswordVisible(!passwordVisible)}>
                {passwordVisible ? <EyeOff size={17} /> : <Eye size={17} />}
              </button>
            </div>
          </label>
          {register && <label className="field-label" htmlFor="confirm-password">Confirm password
            <input id="confirm-password" ref={confirmationInput} data-password type={passwordVisible ? "text" : "password"} value={confirmation}
              onChange={event => setConfirmation(event.target.value)} placeholder="Repeat password"
              required autoComplete="new-password" maxLength={256} aria-invalid={showMismatch || undefined}
              aria-describedby={showMismatch ? "password-mismatch" : undefined} />
          </label>}
          {showMismatch && <p id="password-mismatch" className="inline-error" role="alert">Passwords don’t match.</p>}
          {failure && <div className="inline-error" role="alert">{failure}</div>}
          <button className="button primary signin-submit" disabled={busy} type="submit">
            {busy ? "Connecting…" : register ? "Create account" : "Sign in"} <ArrowRight size={16} />
          </button>
        </form>
        <div className="signin-footer">
          <button className="text-button" onClick={() => { setRegister(!register); resetPassword(); }} disabled={busy}>
            {register ? "Sign in instead" : "Create an account"}
          </button>
          {saved && <button className="text-button" disabled={busy} onClick={() => {
            chooseServer(saved.server);
            setRegister(false);
            setAdvanced(false);
            setUseSaved(true);
          }}>Saved account</button>}
        </div>
      </>}
    </section>
  </main>;
}

const invitation = getCurrentWindow().label === "private-invitation";
createRoot(document.getElementById("root")!).render(<DesktopMenus>
  {invitation ? <PrivateInvitationWindow /> : <App />}
</DesktopMenus>);
