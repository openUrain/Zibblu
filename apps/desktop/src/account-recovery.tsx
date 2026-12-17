import { ChevronRight, Mail, RefreshCw } from "./icons";
import { useEffect, useId, useRef, useState } from "react";
import type { FormEvent } from "react";
import { api, errorMessage } from "./api";
import { Dialog } from "./common";
import { FloatingField } from "./floating-field";
import { actions, t } from "./locale";
import { mobile } from "./platform";

// Match the service's Unicode and UTF-8 limits without asking users to count bytes.
export function newPasswordIssue(password: string) {
  if (Array.from(password).length < 12) return t("Use at least 12 characters.", "密码至少 12 个字符。");
  if (new TextEncoder().encode(password).length > 256) return t("This password is too long.", "密码太长，请缩短后再试。");
  return "";
}

function VerificationCode({ busy }: { busy: boolean }) {
  return <FloatingField label={t("6-digit code", "6 位验证码")} name="code" inputMode="numeric"
    autoComplete="one-time-code" pattern="[0-9]{6}" maxLength={6} readOnly={busy} required autoFocus />;
}

export function RecoveryEmailSettings() {
  const [email, setEmail] = useState<string | null>();
  const [failure, setFailure] = useState("");
  const [attempt, setAttempt] = useState(0);
  const [open, setOpen] = useState(false);

  useEffect(() => {
    let active = true;
    api.recoveryEmail().then(value => { if (active) setEmail(value); })
      .catch(error => { if (active) setFailure(errorMessage(error)); });
    return () => { active = false; };
  }, [attempt]);

  return <>
    <button className="drawer-action settings-row recovery-email-row" type="button" aria-haspopup={failure ? undefined : "dialog"}
      disabled={email === undefined && !failure} onClick={() => {
        if (!failure) { setOpen(true); return; }
        setFailure("");
        setAttempt(value => value + 1);
      }}>
      <span className="device-symbol"><Mail size={19} /></span>
      <span className="recovery-label">{t("Recovery email", "恢复邮箱")}
        <small className="muted" role="status">{email ? t("Verified · " + email, "已验证 · " + email)
          : email === null ? t("Not linked", "未绑定")
          : failure || t("Loading…", "正在读取…")}</small>
      </span>
      {failure ? <span title={actions.retry}><RefreshCw size={16} /><span className="sr-only">{actions.retry}</span></span>
        : <ChevronRight size={16} aria-hidden />}
    </button>
    {open && email !== undefined && <RecoveryEmailDialog current={email} close={() => setOpen(false)}
      saved={value => { setEmail(value); setOpen(false); }} />}
  </>;
}

function RecoveryEmailDialog({ current, close, saved }: {
  current: string | null; close: () => void; saved: (email: string | null) => void;
}) {
  const [stage, setStage] = useState<"email" | "code" | "remove">("email");
  const [address, setAddress] = useState("");
  const [failure, setFailure] = useState("");
  const [busy, setBusy] = useState(false);

  function goTo(next: "email" | "code" | "remove") {
    setFailure("");
    setStage(next);
  }

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy) return;
    const fields = new FormData(event.currentTarget);
    setBusy(true);
    setFailure("");
    try {
      if (stage === "code") {
        saved(await api.verifyRecoveryEmail(address, String(fields.get("code") ?? "")));
      } else if (stage === "remove") {
        await api.unbindRecoveryEmail(String(fields.get("password") ?? ""));
        saved(null);
      } else {
        await api.sendBindingCode(address, String(fields.get("password") ?? ""));
        goTo("code");
      }
    } catch (error) { setFailure(errorMessage(error)); }
    finally { setBusy(false); }
  }

  const title = stage === "remove" ? t("Remove recovery email", "解绑恢复邮箱")
    : stage === "code" ? t("Verify recovery email", "验证恢复邮箱")
    : current ? t("Change recovery email", "更换恢复邮箱") : t("Link recovery email", "绑定恢复邮箱");
  const submitLabel = stage === "remove" ? t("Remove email", "解绑邮箱")
    : stage === "code" ? t("Verify email", "验证邮箱") : t("Send code", "发送验证码");

  return <Dialog title={title} className="recovery-dialog" mobilePage closeDisabled={busy}
    close={mobile && stage !== "email" ? () => goTo("email") : close}>
    <form className="profile-fields" key={stage} onSubmit={event => void submit(event)}>
      {stage === "email" && <FloatingField type="email" name="email" label={t("Email address", "邮箱地址")}
        value={address} onChange={event => setAddress(event.target.value)} autoComplete="email" maxLength={254} readOnly={busy} required autoFocus />}
      {stage === "code" && <>
        <p className="muted" role="status">{t("Code sent to ", "验证码已发至 ")}<bdi>{address}</bdi></p>
        <VerificationCode busy={busy} />
      </>}
      {stage === "remove" && <p className="muted">
        {t("Removing this address turns off email password recovery for your account.", "解绑后，此账号将无法通过邮箱找回密码。")}
      </p>}
      {stage !== "code" && <FloatingField type="password" name="password" label={t("Current password", "当前密码")}
        autoComplete="current-password" maxLength={256} readOnly={busy} required autoFocus={stage === "remove"} />}
      {failure && <p className="inline-error" role="alert">{failure}</p>}
      <div className="dialog-actions">
        {stage === "email" && current && <button className="button subtle" type="button" disabled={busy}
          onClick={() => goTo("remove")}>{t("Remove email", "解绑邮箱")}</button>}
        {stage === "code" && <button className="button subtle" type="button" disabled={busy}
          onClick={() => goTo("email")}>{t("Edit email", "返回修改")}</button>}
        {stage === "remove" && !mobile && <button className="button subtle" type="button" disabled={busy}
          onClick={() => goTo("email")}>{actions.cancel}</button>}
        <button className={stage === "remove" ? "button danger" : "button primary"} disabled={busy} type="submit">
          {busy ? t("Working…", "处理中…") : submitLabel}
        </button>
      </div>
    </form>
  </Dialog>;
}

export function PasswordResetDialog({ server, initialIdentifier, close }: {
  server: string; initialIdentifier: string; close: (resetIdentifier?: string) => void;
}) {
  const [stage, setStage] = useState<"identifier" | "code" | "password" | "done">("identifier");
  const [identifier, setIdentifier] = useState(initialIdentifier);
  const [grant, setGrant] = useState("");
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState("");
  const [resendAt, setResendAt] = useState(0);
  const [remaining, setRemaining] = useState(0);
  const [mismatch, setMismatch] = useState(false);
  const confirmation = useRef<HTMLInputElement>(null);
  const passwordError = useId();

  useEffect(() => {
    if (stage !== "code") return;
    const timer = window.setInterval(() => {
      const seconds = Math.max(0, Math.ceil((resendAt - Date.now()) / 1000));
      setRemaining(seconds);
      if (!seconds) window.clearInterval(timer);
    }, 1000);
    return () => window.clearInterval(timer);
  }, [stage, resendAt]);

  function restart() {
    setStage("identifier");
    setGrant("");
    setMismatch(false);
    setFailure("");
  }

  async function sendCode() {
    if (busy) return;
    setBusy(true);
    setFailure("");
    try {
      await api.sendResetCode(server, identifier);
      setResendAt(Date.now() + 60_000);
      setRemaining(60);
      setStage("code");
    } catch (error) { setFailure(errorMessage(error)); }
    finally { setBusy(false); }
  }

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (stage === "identifier") { await sendCode(); return; }
    if (busy) return;
    const fields = new FormData(event.currentTarget);
    const password = String(fields.get("password") ?? "");
    if (stage === "password") {
      const issue = newPasswordIssue(password);
      if (issue) { setFailure(issue); return; }
    }
    if (stage === "password" && password !== fields.get("confirm")) {
      setFailure("");
      setMismatch(true);
      confirmation.current?.focus();
      return;
    }
    setMismatch(false);
    setBusy(true);
    setFailure("");
    try {
      if (stage === "code") {
        setGrant(await api.verifyResetCode(server, identifier, String(fields.get("code") ?? "")));
        setStage("password");
      } else {
        await api.resetPassword(server, grant, password);
        setGrant("");
        setStage("done");
      }
    } catch (error) { setFailure(errorMessage(error)); }
    finally { setBusy(false); }
  }

  const title = stage === "password" ? t("Set a new password", "设置新密码")
    : stage === "done" ? t("Password reset", "密码已重置") : t("Reset password", "找回密码");
  const submitLabel = stage === "identifier" ? t("Send code", "发送验证码")
    : stage === "code" ? t("Verify code", "验证") : t("Reset password", "重置密码");
  const finish = () => close(identifier.trim());

  return <Dialog title={title} className="recovery-dialog" mobilePage closeDisabled={busy}
    close={stage === "done" ? finish : mobile && stage !== "identifier" ? restart : () => close()}>
    {stage === "done" ? <>
      <div className="dialog-actions"><button className="button primary" type="button" autoFocus onClick={finish}>
        {t("Back to sign in", "返回登录")}
      </button></div>
    </> : <form className="profile-fields" key={stage} onSubmit={event => void submit(event)}>
      {stage === "identifier" && <>
        <p className="muted">{server}</p>
        <FloatingField label={t("Username or verified email", "用户名或已验证邮箱")} name="identifier"
          value={identifier} onChange={event => setIdentifier(event.target.value)}
          autoComplete="username" maxLength={254} readOnly={busy} required autoFocus />
      </>}
      {stage === "code" && <>
        <p className="muted" role="status">{t("If your email is verified, a code will arrive there. It expires in 10 minutes.",
          "验证码将发送至已验证的邮箱，10 分钟内有效。")}</p>
        <VerificationCode key={resendAt} busy={busy} />
      </>}
      {stage === "password" && <>
        <small>{t("At least 12 characters", "密码至少 12 个字符")}</small>
        <FloatingField type="password" name="password" label={t("New password", "新密码")}
          onChange={() => setMismatch(false)} autoComplete="new-password" maxLength={256} readOnly={busy} required autoFocus />
        <FloatingField ref={confirmation} type="password" name="confirm" label={t("Confirm new password", "确认新密码")}
          onChange={() => setMismatch(false)} aria-invalid={mismatch || undefined} aria-describedby={mismatch ? passwordError : undefined}
          autoComplete="new-password" maxLength={256} readOnly={busy} required />
        {mismatch && <p id={passwordError} className="inline-error" role="alert">{t("Passwords don’t match.", "两次输入的密码不一致。")}</p>}
      </>}
      {failure && <p className="inline-error" role="alert">{failure}</p>}
      <div className="dialog-actions">
        {stage !== "identifier" && !mobile && <button className="button subtle"
          type="button" disabled={busy} onClick={restart}>{t("Start over", "重新开始")}</button>}
        {stage === "code" && <button className="button subtle" type="button" disabled={busy || remaining > 0}
          onClick={() => void sendCode()}>{remaining ? t(`Resend in ${remaining}s`, `${remaining} 秒后重发`) : t("Resend", "重发")}</button>}
        <button className="button primary" type="submit" disabled={busy}>
          {busy ? t("Working…", "处理中…") : submitLabel}
        </button>
      </div>
    </form>}
  </Dialog>;
}
