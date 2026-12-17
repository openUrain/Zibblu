import { useCallback, useEffect, useRef, useState } from "react";
import type { CSSProperties, FormEvent } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { listen } from "@tauri-apps/api/event";
import { api, errorMessage } from "./api";
import type { LoginServer } from "./api";
import { Brand, Dialog } from "./common";
import { FloatingField } from "./floating-field";
import { Globe2, Plus, Trash2 } from "./icons";
import { actions, t } from "./locale";
import { desktop } from "./platform";
import { WindowControls, WindowDrag, windows } from "./window-chrome";

// Match the native server identity for default ports, host casing and trailing
// slashes. Do not map paths or credentials onto a valid login server.
export function origin(value: string) {
  const raw = value.trim();
  try {
    const url = new URL(raw);
    if (!url.username && !url.password && url.href === url.origin + "/") return url.origin;
  } catch { /* Invalid input is rejected by the native address validator. */ }
  return raw;
}
export function hostName(value: string) {
  try { return new URL(value).host; }
  catch { return value; }
}

export function usePng(bytes?: number[] | null) {
  const [url, setUrl] = useState<string>();
  useEffect(() => {
    if (!bytes?.length) { setUrl(undefined); return; }
    const next = URL.createObjectURL(new Blob([new Uint8Array(bytes)], { type: "image/png" }));
    setUrl(next);
    return () => URL.revokeObjectURL(next);
  }, [bytes]);
  return url;
}

function ServerImage({ server, official }: { server: LoginServer; official: boolean }) {
  const src = usePng(server.icon);
  const [failed, setFailed] = useState<string>();
  if (official) return <Brand />;
  if (src && src !== failed) return <img alt="" draggable={false} src={src} onError={() => setFailed(src)} />;
  let hash = 0;
  for (const c of server.address) hash = (31 * hash + c.charCodeAt(0)) >>> 0;
  return <svg className="server-fallback" width="52" height="52" viewBox="0 0 52 52" aria-hidden="true">
    <rect width="52" height="52" fill={"hsl(" + (168 + hash % 113) + " 50% 38%)"} />
    <path d="M-8 42 13 20q3-3 6 0l14 14 9-9 18 18v12H-8" fill="#fff" opacity=".22" />
    <path d="m15 33 11-11 11 11M15 25l11-11 11 11" stroke="#fff" strokeWidth="3.5" strokeLinecap="round" strokeLinejoin="round" fill="none" />
    <circle cx="26" cy="36" r="2" fill="white"/>
  </svg>;
}

function ServerForm({ done }: { done?: (item: LoginServer) => void }) {
  const [address, setAddress] = useState("");
  const [note, setNote] = useState("");
  const [saved, setSaved] = useState<LoginServer>();
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState("");
  async function submit(event: FormEvent) {
    event.preventDefault();
    if (busy || !address.trim()) return;
    setBusy(true);
    setFailure("");
    try {
      const url = address.trim();
      const server = await api.submitServer(url.includes("://") ? url : "https://" + url, note.trim());
      if (done) { done(server); return; }
      // The bookmark is already on disk. Closing the window or notifying the
      // picker can fail separately and must never prompt another submission.
      if (server.selected === false) { setSaved(server); return; }
      try { await getCurrentWindow().close(); }
      catch { setSaved(server); }
    } catch (error) { setFailure(errorMessage(error)); }
    finally { setBusy(false); }
  }
  if (saved) return <div className="new-server-form">
    <p role="status">{t("Server saved", "已保存服务器")} · <bdi>{hostName(saved.address)}</bdi></p>
    <button type="button" className="button primary"
      onClick={() => { void getCurrentWindow().close().catch(() => setFailure(t("Can’t close this window. Switch back to sign in.", "无法关闭窗口，请切回登录页。"))); }}>
      {t("Back to sign in", "返回登录")}
    </button>
    {failure && <p className="muted" role="alert">{failure}</p>}
  </div>;
  return <form className="new-server-form" onSubmit={submit}>
    <FloatingField label={t("Server address", "服务器地址")} prefixIcon={<Globe2 size={18} />} id="server"
      autoFocus autoComplete="off" autoCapitalize="none" spellCheck={false} inputMode="url"
      value={address} onChange={event => setAddress(event.target.value)} disabled={busy} required />
    <FloatingField label={t("Label (optional)", "备注（选填）")} id="server-note" autoComplete="off"
      value={note} maxLength={40} onChange={event => setNote(event.target.value)} disabled={busy} />
    {failure && <p className="inline-error" role="alert">{failure}</p>}
    <button className="button primary" type="submit" disabled={busy || !address.trim()}>
      {busy ? actions.saving : t("Add server", "添加服务器")}
    </button>
  </form>;
}

export function UtilityBar() {
  return windows ? <header className="utility-bar"><WindowDrag /><WindowControls compact /></header> : null;
}

export function ServerWindow() {
  return <main className="utility-shell server-window" onKeyDown={event => {
    if (!event.nativeEvent.isComposing && event.key === "Escape") void getCurrentWindow().close();
  }}>
    <UtilityBar />
    <section className="utility-pane">
      <h1>{t("Add server", "添加服务器")}</h1>
      <ServerForm />
    </section>
  </main>;
}

function updated(list: LoginServer[], item: LoginServer) {
  return list.some(entry => entry.address === item.address)
    ? list.map(entry => entry.address === item.address ? item : entry) : [...list, item];
}

export function ServerPicker({ server, official, choose, busy, editing, protectedServers }: {
  server: string; official: string; choose: (server: string) => void; busy: boolean; editing: boolean; protectedServers: Set<string>;
}) {
  const [servers, setServers] = useState<LoginServer[]>([]);
  const [adding, setAdding] = useState(false);
  const [remove, setRemove] = useState<LoginServer>();
  const [failure, setFailure] = useState("");
  const [saving, setSaving] = useState(false);
  const carousel = useRef<HTMLDivElement>(null);
  const opening = useRef(false);
  const refreshOnReturn = useRef(false);
  const touch = useRef<number | undefined>(undefined);
  const wheel = useRef(0);
  const officialUrl = origin(official);
  const address = origin(server);
  const entries: LoginServer[] = [{ address: officialUrl, note: "" }, ...servers.filter(s => s.address !== officialUrl)];
  if (!entries.some(item => item.address === address)) entries.push({ address, note: "" });
  const current = entries.findIndex(item => item.address === address);
  const selected = entries[current];
  const title = (entry: LoginServer) => entry.address === officialUrl
    ? t("Zibblu Online", "Zibblu 在线服务") : [entry.note, hostName(entry.address)].filter(Boolean).join(" · ");
  const selection = useRef({ busy, choose });
  selection.current = { busy, choose };

  const added = useCallback((item: LoginServer) => {
    refreshOnReturn.current = false;
    setServers(previous => updated(previous, { ...item, address: origin(item.address) }));
    setAdding(false);
    setFailure("");
    if (!selection.current.busy) selection.current.choose(item.address);
  }, []);
  useEffect(() => {
    let active = true;
    const receive = listen<LoginServer>("zibblu-server-selected", event => { if (active) added(event.payload); });
    const icon = listen<LoginServer>("zibblu-server-icon", ({ payload }) => {
      if (active) setServers(previous => previous.map(item => item.address === payload.address ? { ...item, icon: payload.icon } : item));
    });
    let version = 0;
    function load(onReturn = false) {
      const request = ++version;
      void api.listServers().then(items => {
        if (!active || request !== version || !Array.isArray(items)) return;
        if (onReturn && !refreshOnReturn.current) return;
        if (onReturn) refreshOnReturn.current = false;
        setServers(previous => onReturn ? items : previous.reduce(updated, items));
      }).catch(error => { if (active && request === version) setFailure(errorMessage(error)); });
    }
    function focused() {
      if (refreshOnReturn.current) load(true);
    }
    load();
    window.addEventListener("focus", focused);
    return () => {
      active = false;
      window.removeEventListener("focus", focused);
      void receive.then(stop => stop());
      void icon.then(stop => stop());
    };
  }, [added]);

  function select(index: number, focus = false) {
    const target = entries[index];
    if (!target || busy || index === current) return;
    setFailure("");
    choose(target.address);
    if (focus) requestAnimationFrame(() => carousel.current?.querySelector<HTMLButtonElement>('[aria-checked="true"]')?.focus());
  }

  function add() {
    if (!desktop) { setAdding(true); return; }
    if (opening.current) return;
    opening.current = true;
    refreshOnReturn.current = true;
    setFailure("");
    void api.openUtility("add-server")
      .catch(error => { refreshOnReturn.current = false; setFailure(errorMessage(error)); })
      .finally(() => { opening.current = false; });
  }

  async function forget() {
    if (!remove || saving || busy || protectedServers.has(remove.address)) return;
    setSaving(true);
    try {
      await api.removeServer(remove.address);
      setServers(list => list.filter(item => item.address !== remove.address));
      if (remove.address === address) choose(officialUrl);
      setRemove(undefined);
    } catch (error) { setFailure(errorMessage(error)); setRemove(undefined); }
    finally { setSaving(false); }
  }

  const addLabel = t("Add server", "添加服务器");
  const removeLabel = t("Remove server", "移除服务器");
  return <div className="server-picker">
    <div className="server-stage">
      <div className="server-stack" ref={carousel} role="radiogroup" aria-label={t("Chat server", "聊天服务器")}
        onKeyDown={event => {
          const next = event.key === "ArrowLeft" ? current - 1 : event.key === "ArrowRight" ? current + 1
            : event.key === "Home" ? 0 : event.key === "End" ? entries.length - 1 : undefined;
          if (next !== undefined) { event.preventDefault(); select(next, true); }
        }}
        onWheel={event => {
          const horizontal = Math.abs(event.deltaX) > Math.abs(event.deltaY);
          if (!horizontal && editing) return;
          const delta = horizontal ? event.deltaX : event.deltaY;
          if (Math.abs(delta) < 4 || Date.now() < wheel.current || event.ctrlKey) return;
          wheel.current = Date.now() + 350;
          select(current + Math.sign(delta));
        }}
        onTouchStart={event => { touch.current = event.touches[0]?.clientX; }}
        onTouchEnd={event => {
          if (touch.current === undefined) return;
          const dx = event.changedTouches[0].clientX - touch.current;
          if (Math.abs(dx) > 30) select(current - Math.sign(dx));
          touch.current = undefined;
        }}>
        {entries.map((entry, index) => {
          const position = index - current;
          return <button type="button" role="radio" key={entry.address}
            disabled={busy} tabIndex={position ? -1 : 0} aria-checked={position === 0} title={title(entry)}
            aria-label={title(entry)} className="server-cover"
            data-offstage={Math.abs(position) > 1}
            style={{ "--offset": Math.max(-2, Math.min(position, 2)) } as CSSProperties}
            onClick={() => select(index)}>
            <ServerImage server={entry} official={index === 0} />
          </button>;
        })}
      </div>
      <button className="server-add" type="button" aria-label={addLabel} title={addLabel} aria-haspopup="dialog" disabled={busy} onClick={add}>
        <Plus size={25} />
      </button>
    </div>
    <div className="server-caption">
      <span role="status" title={selected.address} dir="ltr">{title(selected)}</span>
      {current > 0 && <button className="server-remove" type="button" aria-label={removeLabel} title={removeLabel}
        disabled={busy} onClick={() => setRemove(selected)}><Trash2 size={14} /></button>}
    </div>
    {failure && <p className="inline-error" role="alert">{failure}</p>}
    {adding && <Dialog title={addLabel} close={() => setAdding(false)}><ServerForm done={added} /></Dialog>}
    {remove && <Dialog title={removeLabel} close={() => setRemove(undefined)} closeDisabled={saving}>
      <p className="server-detail" dir="ltr">{remove.address}</p>
      {protectedServers.has(remove.address)
        ? <p>{t("First forget the saved accounts for this server.", "先忘记这台服务器上的已存账号。")}</p>
        : <button type="button" className="button danger" disabled={saving} onClick={() => void forget()}>{removeLabel}</button>}
    </Dialog>}
  </div>;
}
