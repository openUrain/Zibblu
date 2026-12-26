import { Camera, ImageUp } from "./icons";
import { useContext, useEffect, useRef, useState } from "react";
import jsQR from "jsqr";
import QRCode from "qrcode";
import { api, errorMessage } from "./api";
import type { GroupPreview, PrivateCode, Session, User } from "./api";
import { Avatar, Dialog, People, PersonAvatar, ChatTime, displayName } from "./common";
import { ios } from "./ios";
import { mobile } from "./platform";
import { t } from "./locale";

export type SharedCode = {
  kind: "contact" | "group" | "private" | "login";
  value: string;
  name: string;
  expiresAt?: number;
  accountId?: string;
};

export function ShareQr({ code, server, close }: { code: SharedCode; server: string; close: () => void }) {
  return <Dialog title={code.name} close={close}><QrContent code={code} server={server} /></Dialog>;
}

export function QrContent({ code, server }: { code: SharedCode; server: string }) {
  const { kind, value, expiresAt, accountId } = code;
  const [image, setImage] = useState("");
  const [error, setError] = useState("");
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    let current = true;
    setImage("");
    setError("");
    const url = new URL("zibblu://" + kind);
    url.searchParams.set("server", server);
    url.searchParams.set("v", value);
    if (kind === "contact" && accountId) url.searchParams.set("id", accountId);
    QRCode.toDataURL(url.toString(), { width: 320, margin: 2, errorCorrectionLevel: "M" })
      .then(value => { if (current) setImage(value); })
      .catch(() => { if (current) setError(t("Could not generate this QR code.", "无法生成此二维码。")); });
    const tick = expiresAt ? window.setTimeout(() => setNow(expiresAt), Math.max(0, expiresAt - Date.now())) : undefined;
    return () => { current = false; window.clearTimeout(tick); };
  }, [kind, value, expiresAt, server, accountId]);
  const expired = expiresAt !== undefined && now >= expiresAt;
  return <div className="qr-content">
      {error && <p className="inline-error" role="alert">{error}</p>}
      {expired
        ? <p role="status">{t("This QR code expired.", "此二维码已过期。")}</p>
        : image ? <img className="qr-image" src={image} alt={code.name} />
        : !error && <p role="status">{t("Creating QR code…", "正在生成二维码…")}</p>}
      {code.kind === "private" && !expired &&
        <p>{t("Anyone with this code on the allowed LAN can join. They receive messages sent after they join.", "允许的局域网内，持有此二维码的人都可以加入。对方只能收到加入后发送的消息。")}</p>}
      {code.expiresAt && !expired && <p className="muted">{t("Expires", "到期时间")}{" "}<ChatTime value={code.expiresAt} />
      </p>}
  </div>;
}

type ScanResult =
  | { kind: "contact"; user: User; legacy: boolean }
  | { kind: "group"; group: GroupPreview; code: string }
  | { kind: "private"; code: PrivateCode }
  | { kind: "login"; id: string; key: string };

export function ScanQr({ session, close, contactFound, groupJoined, privateJoined }: {
  session: Session; close: () => void; contactFound: (user: User) => void;
  groupJoined: (id: string) => void; privateJoined: (id: string) => void;
}) {
  const { remarks } = useContext(People);
  const [camera, setCamera] = useState(false);
  const [failure, setFailure] = useState("");
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<ScanResult>();
  const video = useRef<HTMLVideoElement>(null);
  const mounted = useRef(true);

  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);

  async function decode(text: string) {
    setCamera(false);
    setBusy(true);
    setFailure("");
    const invalid = t("This is not a Zibblu QR code.", "这不是 Zibblu 二维码。");
    const invalidPrivate = t("This private QR code is invalid.", "此私密聊天二维码无效。");
    try {
      if (text.length > 4096) throw new Error(invalid);
      let url: URL;
      try { url = new URL(text); } catch { throw new Error(invalid); }
      const value = url.searchParams.get("v");
      if (url.protocol !== "zibblu:" || !value) throw new Error(invalid);
      if (url.searchParams.get("server") !== session.server) throw new Error(t("This code belongs to a different Zibblu server.", "此二维码属于其他 Zibblu 服务器。"));
      if (url.hostname === "login" && mobile) {
        const [id, key, extra] = value.split(".");
        if (extra !== undefined || !/^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i.test(id) || !/^[0-9a-f]{64}$/i.test(key)) {
          throw new Error(t("This sign-in code is invalid.", "此登录二维码无效。"));
        }
        if (mounted.current) setResult({ kind: "login", id, key });
      } else if (url.hostname === "contact") {
        const ids = url.searchParams.getAll("id");
        if (ids.length > 1 || url.searchParams.getAll("v").length !== 1) throw new Error(invalid);
        const user = await api.findUser(value);
        if (ids.length && ids[0] !== user.id) {
          throw new Error(t("This public ID has changed owners. Ask for a new code.", "此公开 ID 已更换所有者，请向对方索取新的二维码。"));
        }
        if (user.id === session.user.id) throw new Error(t("This is your own contact code.", "这是你自己的好友二维码。"));
        if (mounted.current) setResult({ kind: "contact", user, legacy: !ids.length });
      } else if (url.hostname === "group") {
        const group = await api.groupPreview(value);
        if (mounted.current) setResult({ kind: "group", group, code: value });
      } else if (url.hostname === "private") {
        let code: PrivateCode;
        try { code = JSON.parse(value); } catch { throw new Error(invalidPrivate); }
        if (!code || typeof code.room !== "string" || typeof code.expires_at !== "number") {
          throw new Error(invalidPrivate);
        }
        if (code.expires_at <= Date.now()) throw new Error(t("This private QR code expired.", "此私密聊天二维码已过期。"));
        setResult({ kind: "private", code });
      } else {
        throw new Error(invalid);
      }
    } catch (error) {
      if (mounted.current) setFailure(errorMessage(error));
    } finally {
      if (mounted.current) setBusy(false);
    }
  }

  useEffect(() => {
    if (!camera) return;
    let stopped = false;
    let stream: MediaStream | undefined;
    let timer: number | undefined;
    const player = video.current;
    const canvas = document.createElement("canvas");
    function scan() {
      if (stopped || !player) return;
      const result = readImage(canvas, player, player.videoWidth, player.videoHeight);
      if (result) void decode(result);
      else timer = window.setTimeout(scan, 160);
    }
    async function start() {
      try {
        stream = await navigator.mediaDevices.getUserMedia({ video: { facingMode: "environment" }, audio: false });
        if (stopped || !player) { stream.getTracks().forEach(track => track.stop()); return; }
        player.srcObject = stream;
        await player.play();
        scan();
      } catch {
        if (!stopped) {
          setCamera(false);
          setFailure(t("Camera unavailable. Choose a QR image or allow camera access.", "摄像头不可用。请选择二维码图片或允许摄像头访问。"));
        }
      }
    }
    void start();
    return () => {
      stopped = true;
      window.clearTimeout(timer);
      stream?.getTracks().forEach(track => track.stop());
      if (player) player.srcObject = null;
    };
  }, [camera]);

  async function image() {
    setCamera(false);
    setFailure("");
    setBusy(true);
    try {
      const bytes = await api.pickImage(false);
      if (!bytes.byteLength) return;
      const bitmap = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
      try {
        const text = readImage(document.createElement("canvas"), bitmap, bitmap.width, bitmap.height);
        if (!text) throw new Error(t("No QR code was found in this image.", "没有在图片中识别到二维码。"));
        if (mounted.current) await decode(text);
      } finally { bitmap.close(); }
    } catch (error) { if (mounted.current) setFailure(errorMessage(error)); }
    finally { if (mounted.current) setBusy(false); }
  }

  async function startCamera() {
    setFailure("");
    if (!ios) { setCamera(!camera); return; }
    setBusy(true);
    try {
      const code = await api.scanIosQr();
      if (code && mounted.current) await decode(code);
    } catch (error) { if (mounted.current) setFailure(errorMessage(error)); }
    finally { if (mounted.current) setBusy(false); }
  }

  async function confirm() {
    if (!result || busy) return;
    setBusy(true);
    setFailure("");
    try {
      if (result.kind === "contact") {
        if (mounted.current) contactFound(result.user);
      } else if (result.kind === "group") {
        const id = await api.groupJoin(result.code);
        if (mounted.current) groupJoined(id);
      } else if (result.kind === "login") {
        await api.approveQrSignIn(session.server, result.id, result.key);
        if (mounted.current) close();
      } else {
        const id = await api.scanPrivate(result.code);
        if (mounted.current) privateJoined(id);
      }
    } catch (error) {
      if (mounted.current) setFailure(errorMessage(error));
    } finally { if (mounted.current) setBusy(false); }
  }

  const name = result?.kind === "contact" ? displayName(result.user, remarks) : "";
  const ownName = remarks[session.user.id]?.trim();
  return <Dialog title={t("Scan a QR code", "扫一扫")} mobilePage closeDisabled={busy} close={close}>
    <div className="qr-content">
      {camera && <video className="qr-camera" ref={video} muted playsInline />}
      {result ? <>
        {result.kind === "contact" && <><PersonAvatar user={result.user} large />
          {name === result.user.handle || name === "@" + result.user.handle
            ? <strong>@{result.user.handle}</strong>
            : <><strong>{name}</strong><small>@{result.user.handle}</small></>}
          {result.legacy && <small>{t("This older code only identifies a public ID. Confirm the person before adding them.", "旧版二维码仅包含公开 ID，添加前请核实对方身份。")}</small>}</>}
        {result.kind === "group" && <><Avatar seed={result.group.id} name={result.group.title} large />
          <strong>{result.group.title}</strong><p>{result.group.member_count}{t(" members · New messages only", " 位成员 · 仅接收新消息")}</p></>}
        {result.kind === "private" && <p>{t("Join this temporary private chat over the local network.", "通过局域网加入此临时私密聊天。")}</p>}
        {result.kind === "login" && <p>{ownName
          ? t(`Allow the computer to sign in as ${ownName}?`, `允许这台电脑以 ${ownName} 的身份登录？`)
          : t("Allow the computer to sign in to this account?", "允许这台电脑登录当前账号？")}</p>}
        <button className="button primary" disabled={busy} onClick={() => void confirm()}>
          {busy ? t("Working…", "处理中…") : result.kind === "login" ? t("Approve sign-in", "确认登录")
            : result.kind === "contact" ? t("View profile", "查看资料") : result.kind === "private"
              ? t("Join private chat", "加入私密聊天") : t("Join group", "加入群聊")}
        </button>
      </> : <div className="qr-actions">
        <button className={camera ? "button subtle" : "button primary"} disabled={busy} onClick={() => void startCamera()}>
          <Camera size={21} /> {camera ? t("Stop camera", "关闭相机") : t("Use camera", "打开相机")}
        </button>
        <button className="button subtle" disabled={busy} onClick={() => void image()}>
          <ImageUp size={21} /> {t("Choose QR image", "从图片识别")}
        </button>
      </div>}
      {failure && <p className="inline-error" role="alert">{failure}</p>}
    </div>
  </Dialog>;
}

function readImage(canvas: HTMLCanvasElement, source: CanvasImageSource, width: number, height: number) {
  if (!width || !height) return undefined;
  const scale = Math.min(1, 1024 / Math.max(width, height));
  canvas.width = Math.max(1, Math.round(width * scale));
  canvas.height = Math.max(1, Math.round(height * scale));
  const context = canvas.getContext("2d", { willReadFrequently: true });
  if (!context) return undefined;
  context.drawImage(source, 0, 0, canvas.width, canvas.height);
  const pixels = context.getImageData(0, 0, canvas.width, canvas.height);
  return jsQR(pixels.data, canvas.width, canvas.height)?.data;
}
