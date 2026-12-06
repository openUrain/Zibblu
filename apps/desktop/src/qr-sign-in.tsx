import { useEffect, useState } from "react";
import { api, errorMessage } from "./api";
import type { Session, User } from "./api";
import { Dialog } from "./common";
import { t } from "./locale";
import { QrContent } from "./qr";
import type { SharedCode } from "./qr";

export function QrSignIn({ server, close, signedIn }: { server: string; close: () => void; signedIn: (session: Session) => void }) {
  const [attempt, setAttempt] = useState(0);
  const [qr, setQr] = useState<{ id: string; server: string; code: SharedCode }>();
  const [account, setAccount] = useState<User>();
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState("");

  useEffect(() => {
    let active = true;
    let id: string | undefined;
    let poll: number | undefined;
    let expiry: number | undefined;
    setQr(undefined);
    setAccount(undefined);
    setFailure("");

    async function start() {
      try {
        const challenge = await api.startQrSignIn(server);
        id = challenge.id;
        if (!active) { await api.cancelQrSignIn(id); return; }
        const ttl = challenge.expires_in * 1000;
        setQr({ id, server: challenge.server, code: { kind: "login", name: t("Sign-in code", "登录二维码"),
          value: challenge.value, expiresAt: Date.now() + ttl } });
        expiry = window.setTimeout(() => {
          setQr(undefined);
          setAccount(undefined);
          setFailure(t("This sign-in code expired.", "登录二维码已过期。"));
          window.clearTimeout(poll);
        }, ttl);
        const check = async () => {
          try {
            const account = await api.qrSignInStatus(challenge.id);
            if (!active) return;
            if (account) setAccount(account);
            else poll = window.setTimeout(check, 1200);
          } catch (error) { if (active) setFailure(errorMessage(error)); }
        };
        poll = window.setTimeout(check, 1200);
      } catch (error) { if (active) setFailure(errorMessage(error)); }
    }
    void start();
    return () => {
      active = false;
      window.clearTimeout(poll);
      window.clearTimeout(expiry);
      if (id) void api.cancelQrSignIn(id).catch(() => {});
    };
  }, [server, attempt]);

  async function finish() {
    if (!account || !qr || busy) return;
    setBusy(true);
    try { signedIn(await api.finishQrSignIn(qr.id, account.id)); }
    catch (error) { setFailure(errorMessage(error)); }
    finally { setBusy(false); }
  }

  return <Dialog title={t("Sign in with your phone", "用手机扫码登录")} close={close} closeDisabled={busy}>
    {failure ? <>
      <p className="inline-error" role="alert">{failure}</p>
      <button className="button subtle" disabled={busy} onClick={() => setAttempt(current => current + 1)}>{t("Get a new code", "重新生成二维码")}</button>
    </> : account ? <div className="qr-content">
      <button className="button primary" disabled={busy} onClick={() => void finish()}>{t(`Continue as ${account.handle}`, `以 ${account.handle} 的身份登录`)}</button>
    </div> : qr ? <>
      <p className="muted">{t("Open Zibblu on your phone and scan this code.", "打开手机上的 Zibblu，用扫一扫识别这个二维码。")}</p>
      <QrContent code={qr.code} server={qr.server} />
    </> : <p role="status">{t("Getting a sign-in code…", "正在生成登录二维码…")}</p>}
  </Dialog>;
}
