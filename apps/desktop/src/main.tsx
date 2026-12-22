import { FloatingField } from "./floating-field";
import { ChevronLeft, Eye, EyeOff, Monitor, QrCode } from "./icons";
import { lazy, Suspense, useCallback, useEffect, useRef, useState } from "react";
import type { FormEvent } from "react";
import { createRoot } from "react-dom/client";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { listen } from "@tauri-apps/api/event";
import { api, errorMessage, isExpired } from "./api";
import { PasswordResetDialog, newPasswordIssue } from "./account-recovery";
import type { CloseAction, Preferences, SavedAccount, Session } from "./api";
import { CompactWindowBar } from "./common";
import { AccountPicker, SavedIdentity, UsernameField, accountKey, signInChoices } from "./account-picker";
import { ServerPicker, ServerWindow, UtilityBar, origin } from "./login-servers";
import { DesktopMenus } from "./context-menu";
import { setupMobileLayout } from "./ios";
import { desktop, linux, mobile } from "./platform";
import { WindowControls, WindowClosePrompt, WindowDrag, windows } from "./window-chrome";
import { appLanguage, applyAppLanguage, LanguageContext, t } from "./locale";
import type { AppLanguage } from "./locale";
// Keep the cascade independent of which window loads first.
import "./selector.css";
import "katex/dist/katex.min.css";
import "./rich-message.css";
import "./ai.css";
import "./composer-input.css";
import "./file-grid.css";
import "./storage-settings.css";
import "./profile.css";
import "./image-annotator.css";
import "./media-forward-picker.css";
import "./video-trimmer.css";
import "./image-viewer.css";
import "./style.css";
import "./ios.css";
import "./sign-in.css";
import "./preferences.css";
import "./menus.css";

const openUrainMark = new URL("./art/openurain-mark.webp", import.meta.url).href;
const QrSignIn = lazy(() => import("./qr-sign-in").then(module => ({ default: module.QrSignIn })));
const Workspace = lazy(() => import("./workspace").then(module => ({ default: module.Workspace })));
const SettingsWindow = lazy(() => import("./settings-window").then(module => ({ default: module.SettingsWindow })));
const ChatWindow = lazy(() => import("./chat-window").then(module => ({ default: module.ChatWindow })));
const PrivateInvitationWindow = lazy(() => import("./private-chat").then(module => ({ default: module.PrivateInvitationWindow })));
const ImageViewer = lazy(() => import("./image-viewer").then(module => ({ default: module.ImageViewer })));

function App({ initialPreferences, settingsError }: { initialPreferences?: Preferences; settingsError: string }) {
  const [preferences, setPreferences] = useState(initialPreferences);
  const [session, setSession] = useState<Session | undefined>(initialPreferences?.active_session);
  const [notice, setNotice] = useState("");

  async function setCloseAction(action: CloseAction) {
    await api.setCloseAction(action);
    setPreferences(current => current && { ...current, close_action: action });
  }
  const signedOut = useCallback((message?: string) => {
    setNotice(message ?? "");
    setSession(undefined);
    setPreferences(undefined);
    void api.preferences().then(setPreferences).catch(error => {
      setNotice(errorMessage(error));
      if (initialPreferences) setPreferences({ ...initialPreferences, saved_account: undefined, saved_accounts: [], active_session: undefined });
    });
  }, [initialPreferences]);

  useEffect(() => {
    const close = listen<CloseAction>("zibblu-close-action", ({ payload }) =>
      setPreferences(current => current && { ...current, close_action: payload }));
    const quiet = listen<boolean>("zibblu-private-quiet", ({ payload }) =>
      setPreferences(current => current && { ...current, private_quiet: payload }));
    return () => { void close.then(stop => stop()); void quiet.then(stop => stop()); };
  }, []);

  return <CompactWindowBar.Provider value={desktop && !session ? <UtilityBar /> : undefined}>
    {windows && !session && (!preferences || settingsError) && <header className="auth-titlebar">
      <WindowDrag /><WindowControls compact />
    </header>}
    {settingsError ? <main className="boot"><p className="inline-error" role="alert">{settingsError}</p></main>
    : !preferences ? <main className="boot"><span role="status">{t("Opening Zibblu…", "正在打开 Zibblu…")}</span></main>
    : session ? <Workspace session={session} closeAction={preferences.close_action} setCloseAction={setCloseAction}
      language={appLanguage()} setLanguage={async language => {
        await api.setAppLanguage(language);
        renderApp(language);
      }}
      privateQuiet={preferences.private_quiet} setPrivateQuiet={async quiet => {
        await api.setPrivateQuiet(quiet);
        setPreferences(current => current && { ...current, private_quiet: quiet });
      }} signedOut={signedOut} />
    : <SignIn initialServer={preferences.server} officialServer={preferences.official_server}
      initialAccounts={preferences.saved_accounts ?? (preferences.saved_account ? [preferences.saved_account] : [])} notice={notice} signedIn={result => {
      setPreferences(current => current && { ...current, server: result.server, saved_account: undefined, saved_accounts: undefined });
      setSession(result);
    }} />}
    {windows && <WindowClosePrompt save={setCloseAction} />}
  </CompactWindowBar.Provider>;
}

function SignIn({ initialServer, officialServer, initialAccounts, notice, signedIn }: {
  initialServer: string; officialServer: string; initialAccounts: SavedAccount[]; notice: string; signedIn: (session: Session) => void;
}) {
  const [accounts, setAccounts] = useState(initialAccounts);
  const [useSaved, setUseSaved] = useState(true);
  const [credential, setCredential] = useState<SavedAccount>();
  const [register, setRegister] = useState(false);
  const [server, setServer] = useState(initialServer);
  const [handle, setHandle] = useState("");
  const [password, setPassword] = useState("");
  const [confirmation, setConfirmation] = useState("");
  const picker = useRef<HTMLDivElement>(null);
  const retryAccount = useRef<string>(undefined);
  const usernameInput = useRef<HTMLInputElement>(null);
  const passwordInput = useRef<HTMLInputElement>(null);
  const confirmationInput = useRef<HTMLInputElement>(null);
  const nextFocus = useRef<"username" | "password">(undefined);
  const [passwordVisible, setPasswordVisible] = useState(false);
  const [checkConfirmation, setCheckConfirmation] = useState(false);
  const [failure, setFailure] = useState(notice);
  const [busy, setBusy] = useState(false);
  const [qrOpen, setQrOpen] = useState(false);
  const [accountAvailable, setAccountAvailable] = useState<boolean>();
  const [legacy, setLegacy] = useState(false);
  const official = origin(server) === origin(officialServer);
  const [browserSignIn, setBrowserSignIn] = useState(false);
  useEffect(() => {
    let active = true;
    setAccountAvailable(undefined);
    if (official) void api.accountSignInAvailable(server)
      .then(available => { if (active) setAccountAvailable(available); })
      .catch(() => { if (active) setAccountAvailable(false); });
    return () => { active = false; };
  }, [server, officialServer]);

  async function signInWithOpenUrain() {
    if (busy) return;
    setBusy(true);
    setBrowserSignIn(true);
    setFailure("");
    try { signedIn(await api.loginWithOpenUrain()); }
    catch (error) { setFailure(errorMessage(error)); }
    finally { setBrowserSignIn(false); setBusy(false); }
  }
  const [resetOpen, setResetOpen] = useState(false);
  const autoRestored = useRef(false);
  const { serverAccounts, picking, addingAccount, localAccounts } = signInChoices(accounts, server, useSaved, register);
  const identity = credential && credential.user.handle === handle && localAccounts.includes(credential) ? credential : undefined;
  const mismatch = register && confirmation !== password;
  const showMismatch = mismatch && checkConfirmation;

  useEffect(() => {
    if (busy || qrOpen) return;
    if (picking) {
      const tiles = picker.current?.querySelectorAll<HTMLButtonElement>(".signin-account");
      const index = serverAccounts.findIndex(account => accountKey(account) === retryAccount.current);
      tiles?.[Math.max(0, index)]?.focus();
      retryAccount.current = undefined;
    } else if (nextFocus.current) {
      (nextFocus.current === "password" ? passwordInput : usernameInput).current?.focus();
      nextFocus.current = undefined;
    }
  }, [picking, busy, accounts, qrOpen]);

  function forgotten(account: SavedAccount) {
    setCredential(undefined);
    setAccounts(previous => previous.filter(item => accountKey(item) !== accountKey(account)));
    if (serverAccounts.length === 1) nextFocus.current = "username";
  }

  function chooseServer(address: string) {
    if (origin(address) === origin(server)) return;
    nextFocus.current = undefined;
    retryAccount.current = undefined;
    setServer(address);
    setLegacy(false);
    setUseSaved(true);
    setRegister(false);
    setHandle("");
    setQrOpen(false);
    setResetOpen(false);
    resetPassword();
  }

  function resetPassword() {
    setCredential(undefined);
    setPassword("");
    setConfirmation("");
    setPasswordVisible(false);
    setCheckConfirmation(false);
    setFailure("");
  }

  async function restore(account: SavedAccount) {
    if (busy) return;
    setBusy(true);
    setFailure("");
    try { signedIn(await api.restoreSession(account)); }
    catch (error) {
      if (isExpired(error)) {
        forgotten(account);
        setServer(account.server);
        setUseSaved(false);
        resetPassword();
        setHandle(account.user.handle);
        nextFocus.current = "password";
      } else if (picking) {
        retryAccount.current = accountKey(account);
      }
      setFailure(errorMessage(error));
    } finally { setBusy(false); }
  }

  useEffect(() => {
    if (mobile && picking && !autoRestored.current) {
      autoRestored.current = true;
      void restore(accounts[0]);
    }
  }, [accounts, picking]);

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (busy) return;
    if (identity) { await restore(identity); return; }
    if (register) {
      const issue = newPasswordIssue(password);
      if (issue) { setFailure(issue); passwordInput.current?.focus(); return; }
    }
    if (mismatch) {
      setFailure("");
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

  const qrLabel = qrOpen ? (picking ? t("Back to accounts", "返回账号选择") : t("Sign in with a password", "密码登录")) : t("Sign in with your phone", "扫码登录");
  const back = () => {
    setRegister(false);
    setUseSaved(true);
    setHandle("");
    resetPassword();
  };

  const accountProvider = official && <div className="signin-account-provider">
    <button className="button primary signin-submit" type="button" disabled={busy || !accountAvailable} onClick={() => void signInWithOpenUrain()}>
      {windows && <img className="signin-account-mark" src={openUrainMark} alt="" />}
      <span>{t("Continue with openUrain Account", "使用 openUrain 账号登录")}</span>
    </button>
    {browserSignIn && !desktop && <button className="text-button" type="button" onClick={() => void api.cancelOpenUrainSignIn().catch(() => {})}>
      {t("Cancel", "取消")}
    </button>}
    {browserSignIn && <p className="muted" role="status">{t("Continue in your browser, then return to Zibblu.", "请在浏览器完成登录，然后返回 Zibblu。")}</p>}
  </div>;

  return <main className="signin" onKeyDown={event => {
    if (event.key !== "Escape" || busy || event.nativeEvent.isComposing || event.defaultPrevented
      || (event.target as Element).closest("dialog")) return;
    if (qrOpen) setQrOpen(false);
    else if (addingAccount) back();
  }}>
    {desktop && <header className="auth-titlebar">
      <WindowDrag />
      {!register && <button className="icon-button signin-qr" type="button" disabled={busy}
        aria-label={qrLabel} title={qrLabel} onClick={() => setQrOpen(shown => !shown)}>
        {qrOpen ? <Monitor size={19} /> : <QrCode size={18} />}
      </button>}
      {windows && <WindowControls compact />}
    </header>}
    {qrOpen ? <section className="signin-form signin-code">
      <Suspense fallback={<p role="status">{t("Getting a sign-in code…", "正在生成登录二维码…")}</p>}>
        <QrSignIn server={server} signedIn={signedIn} busy={busy} setBusy={setBusy} />
      </Suspense>
    </section> : <section className={"signin-form" + (picking ? " picking" : "")}>
      <header className="signin-heading">
        {addingAccount && <button className="icon-button signin-back" type="button" disabled={busy}
          aria-label={t("Back to accounts", "返回账号选择")} title={t("Back to accounts", "返回账号选择")} onClick={back}>
          <ChevronLeft size={20} /></button>}
        <h1>{register ? t("Create an account", "创建账号") : t("Sign in to Zibblu", "登录 Zibblu")}</h1>
      </header>
      {(desktop || !picking) && <ServerPicker server={server} official={officialServer} choose={chooseServer} busy={busy}
        editing={!!(handle || password || confirmation)}
        protectedServers={new Set(accounts.map(account => origin(account.server)))} />}
      {picking ? <div className="signin-saved" ref={picker}>
        <AccountPicker accounts={serverAccounts} official={officialServer} busy={busy} select={account => void restore(account)}
          forgotten={forgotten} other={() => {
            nextFocus.current = "username";
            setUseSaved(false);
            setHandle("");
            resetPassword();
          }} />
        {busy && <p className="muted" role="status">{t("Connecting…", "正在连接…")}</p>}
        {failure && <div className="inline-error" role="alert">{failure}</div>}
      </div> : official && !legacy && !identity ? <div className="signin-unified">
        <p className="muted">{accountAvailable === false
          ? t("Account sign-in is temporarily unavailable on this device.", "此设备暂时无法使用 openUrain 账号登录。")
          : t("Use your openUrain Account. You can sign up or reset your password in the browser.", "使用 openUrain 账号。注册和找回密码均在浏览器中完成。")}</p>
        {accountProvider}
        <button type="button" className="text-button" disabled={busy} onClick={() => { setLegacy(true); setFailure(""); }}>
          {t("Use a legacy Zibblu account", "使用旧版 Zibblu 账号")}
        </button>
      </div> : <>
        <form onSubmit={submit}>
          {official && <p className="muted">{t("For legacy Zibblu accounts only. To reset your openUrain password, return to Account sign-in.", "仅供旧版 Zibblu 账号登录。找回 openUrain 密码请返回账号登录页。")}</p>}
          <UsernameField key={origin(server) + String(register)} inputRef={usernameInput} value={handle}
            accounts={localAccounts} disabled={busy}
            onEdit={value => { setHandle(value); setCredential(undefined); }}
            choose={account => {
              resetPassword();
              setHandle(account.user.handle);
              setCredential(account);
            }} />
          {identity ? <SavedIdentity account={identity} disabled={busy} usePassword={() => {
            resetPassword();
            requestAnimationFrame(() => passwordInput.current?.focus());
          }} /> :
          <FloatingField label={t("Password", "密码")} id="password" fieldClass="password-field" trailingAction={
              <button className="icon-button" type="button" aria-label={passwordVisible ? t("Hide password", "隐藏密码") : t("Show password", "显示密码")}
                aria-controls={register ? "password confirm-password" : "password"} onClick={() => setPasswordVisible(!passwordVisible)}>
                {passwordVisible ? <EyeOff size={18} /> : <Eye size={18} />}
              </button>
            } ref={passwordInput} data-password type={passwordVisible ? "text" : "password"} value={password}
                onChange={event => setPassword(event.target.value)} required
                autoComplete={register ? "new-password" : "current-password"}
                maxLength={256} />}
          {register && <FloatingField label={t("Confirm password", "确认密码")} id="confirm-password" ref={confirmationInput} data-password type={passwordVisible ? "text" : "password"} value={confirmation}
              onChange={event => setConfirmation(event.target.value)}
              required autoComplete="new-password" maxLength={256} aria-invalid={showMismatch || undefined}
              aria-describedby={showMismatch ? "password-mismatch" : undefined} />}
          {showMismatch && <p id="password-mismatch" className="inline-error" role="alert">{t("Passwords don’t match.", "两次输入的密码不一致。")}</p>}
          {failure && <div className="inline-error" role="alert">{failure}</div>}
          <button className="button primary signin-submit" disabled={busy} type="submit">
            {busy ? t("Connecting…", "正在连接…") : register ? t("Create account", "创建账号") : t("Sign in", "登录")}
          </button>
        </form>
        <div className="signin-footer-links">
          {official ? <button className="text-button" type="button" disabled={busy} onClick={() => {
            resetPassword(); setHandle(""); setLegacy(false); setRegister(false); setFailure("");
          }}>{t("Return to openUrain Account", "返回 openUrain 账号登录")}</button> :
          <button className="text-button" type="button" onClick={() => { setRegister(!register); resetPassword(); }} disabled={busy}>
            {register ? t("Back to sign in", "返回登录") : t("Create an account", "创建账号")}
          </button>}
          {!official && !register && <button className="text-button" type="button" disabled={busy} onClick={() => setResetOpen(true)}>
            {t("Forgot password?", "忘记密码？")}
          </button>}
        </div>
      </>}
      {!official && resetOpen && <PasswordResetDialog server={server} initialIdentifier={handle}
        close={identifier => {
          setResetOpen(false);
          if (identifier === undefined) return;
          const username = identifier.includes("@") ? "" : identifier;
          setUseSaved(false);
          setHandle(username);
          resetPassword();
          requestAnimationFrame(() => (username ? passwordInput : usernameInput).current?.focus());
        }} />}
    </section>}
  </main>;
}

const tabFocus = "data-tab-focus";
document.addEventListener("keydown", event => {
  if (event.key === "Tab" && !event.defaultPrevented && !event.altKey && !event.ctrlKey && !event.metaKey) {
    document.documentElement.setAttribute(tabFocus, "");
  }
});
document.addEventListener("pointerdown", () => document.documentElement.removeAttribute(tabFocus), true);

// Scroll events don't bubble. One passive listener also covers dialogs,
// virtual lists and independent windows without reading their layout.
if (desktop) {
  const timers = new WeakMap<Element, number>();
  document.addEventListener("scroll", event => {
    const target = event.target;
    if (!(target instanceof Element)) return;
    const pending = timers.get(target);
    if (pending === undefined) target.setAttribute("data-scrolling", "");
    else window.clearTimeout(pending);
    timers.set(target, window.setTimeout(() => {
      target.removeAttribute("data-scrolling");
      timers.delete(target);
    }, 720));
  }, { capture: true, passive: true });
}

document.body.classList.toggle("windows", desktop);
document.body.classList.toggle("linux", linux);
setupMobileLayout();
const label = getCurrentWindow().label;
const isChatWindow = /^chat-[0-9a-f]{32}$/i.test(label);
const root = createRoot(document.getElementById("root")!);
let initialPreferences: Preferences | undefined;
let settingsError = "";
let ready = false;

function renderApp(language?: AppLanguage) {
  applyAppLanguage(language);
  root.render(<LanguageContext.Provider value={appLanguage()}>
    <Suspense fallback={<main className="boot boot-pending" role="status" aria-label={t("Loading…", "正在加载…")} />}>
      {label === "image-viewer" ? <ImageViewer /> : label === "add-server" ? <ServerWindow /> : <DesktopMenus>
        {label === "settings" ? <CompactWindowBar.Provider value={<UtilityBar />}><SettingsWindow /></CompactWindowBar.Provider>
          : label === "private-invitation" ? <PrivateInvitationWindow /> : isChatWindow ? <ChatWindow />
          : <App initialPreferences={initialPreferences} settingsError={settingsError} />}
      </DesktopMenus>}
    </Suspense>
  </LanguageContext.Provider>);
}

void (async () => {
  let activeLanguage: AppLanguage | undefined;
  await listen<AppLanguage>("zibblu-app-language", event => {
    activeLanguage = event.payload;
    if (ready) renderApp(activeLanguage);
  }).catch(() => {});
  let savedLanguage: AppLanguage | null | undefined;
  try {
    if (label === "main") {
      initialPreferences = await api.preferences();
      savedLanguage = initialPreferences.app_language;
    } else {
      savedLanguage = await api.appLanguage();
    }
  }
  catch (error) { settingsError = errorMessage(error); }
  ready = true;
  renderApp(activeLanguage ?? savedLanguage ?? undefined);
})();
