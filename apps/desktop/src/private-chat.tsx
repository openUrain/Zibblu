import { ComposerInput } from "./composer-input";
import { RichMessage } from "./rich-message";
import { LatestJump } from "./timeline-jumps";
import { ArrowLeft, Copy, Ghost, QrCode, UserPlus } from "./icons";
import { listen } from "@tauri-apps/api/event";
import { Fragment, useCallback, useContext, useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import type { FormEvent } from "react";
import { api, errorMessage } from "./api";
import { copyText, useRowMenu } from "./context-menu";
import { fullClient, ios, windows } from "./platform";
import { t } from "./locale";
import type { Conversation, Directory, PrivateList, PrivateMessage, PrivateSummary, User } from "./api";
import { Avatar, Blank, Choice, Dialog, People, PersonAvatar, displayName, ChatTime, startsTimeGroup } from "./common";

export function usePrivateRooms() {
  const [list, setList] = useState<PrivateList>({ rooms: [], prompt: null });
  const generation = useRef(0);
  const forget = useCallback((id: string) => {
    generation.current += 1;
    setList(current => ({ rooms: current.rooms.filter(room => room.id !== id), prompt: current.prompt === id ? null : current.prompt }));
  }, []);
  useEffect(() => {
    let disposed = false;
    let timer: number | undefined;
    const reset = ios ? listen("ios-private-reset", () => {
      generation.current += 1;
      setList({ rooms: [], prompt: null });
    }) : undefined;
    const accepted = listen<{ id: string }>("private-invitation-accepted", ({ payload }) => {
      generation.current += 1;
      setList(current => ({
        rooms: current.rooms.map(room => room.id === payload.id && room.phase === "invited"
          ? { ...room, phase: "authenticating" } : room),
        prompt: current.prompt === payload.id ? null : current.prompt,
      }));
    });
    async function refresh() {
      const current = generation.current;
      try {
        const next = await api.privateRooms();
        if (!disposed && current === generation.current) setList(next);
      } catch {
        // A failed IPC read does not report a room ending.
      } finally {
        if (!disposed) timer = window.setTimeout(refresh, 500);
      }
    }
    void refresh();
    return () => {
      disposed = true;
      window.clearTimeout(timer);
      void reset?.then(unlisten => unlisten());
      void accepted.then(unlisten => unlisten());
    };
  }, []);
  return { ...list, forget };
}

export function privateSessionActive(room: PrivateSummary) {
  return room.phase === "connected" || room.phase === "suspended" || room.phase === "reconnecting";
}

export function exclusivePrivateRoom(rooms: PrivateSummary[], chat: Conversation | undefined) {
  if (!fullClient || !chat || chat.title != null) return undefined;
  return rooms.find(room => room.conversation === chat.id && privateSessionActive(room));
}

export function PrivateInvitationWindow() {
  const { rooms, prompt } = usePrivateRooms();
  const room = rooms.find(room => room.id === prompt);
  return room ? <InvitePrompt key={room.id} room={room} compact /> : null;
}

export function PrivateInvitationOverlay({ room }: { room: PrivateSummary }) {
  const element = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const dialog = element.current;
    dialog?.showModal();
    return () => dialog?.close();
  }, []);
  return <dialog ref={element} className="private-invite-modal" aria-label={t("Private chat invitation", "私密聊天邀请")}
    onCancel={event => event.preventDefault()}>
    <InvitePrompt room={room} />
  </dialog>;
}

const privatePhaseLabels: Record<PrivateSummary["phase"], [string, string]> = {
  discovering: ["Finding nearby devices", "正在查找附近设备"],
  waiting: ["Waiting for acceptance", "等待对方接受"],
  invited: ["Invitation", "邀请"],
  authenticating: ["Checking account approval", "正在核对账号授权"],
  connected: ["Connected", "已连接"],
  suspended: ["Local network disconnected", "局域网连接已断开"],
  reconnecting: ["Reconnecting on the local network", "正在通过局域网重连"],
  missed: ["Missed invitation", "错过邀请"],
  failed: ["Connection interrupted", "连接已中断"],
  ended: ["Ended", "已结束"],
};

export const privatePhaseLabel = (phase: PrivateSummary["phase"]) => t(...privatePhaseLabels[phase]);

function InvitePrompt({ room, compact = false }: { room: PrivateSummary; compact?: boolean }) {
  const { remarks } = useContext(People);
  const [compactRemarks, setCompactRemarks] = useState<Directory["remarks"]>({});
  useEffect(() => {
    if (!compact) return;
    let current = true;
    void api.directory().then(directory => { if (current) setCompactRemarks(directory.remarks); }).catch(() => {});
    return () => { current = false; };
  }, [compact]);
  const names = compact ? compactRemarks : remarks;
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState("");

  async function respond(accept: boolean) {
    setBusy(true);
    setFailure("");
    try { await api.respondPrivate(room.id, accept); }
    catch (error) { setFailure(errorMessage(error)); setBusy(false); }
  }

  return <div className={"private-invite" + (compact ? " compact" : "")}>
    <Avatar seed={room.host.id} gender={room.host.gender} name={displayName(room.host, names)} large />
    <div className="invite-heading">
      <h2>{displayName(room.host, names)}</h2>
      <p>{t("Private chat invitation · Local network only", "私密聊天邀请 · 仅限局域网")}</p>
    </div>
    {room.invited.length > 1 && <ul className="invitees" aria-label={t("Invited accounts", "受邀账号")} tabIndex={compact ? 0 : undefined}>
      {room.invited.map(person => <li key={person.id}>{displayName(person, names)}</li>)}
    </ul>}
    <div className="private-actions">
      <button className="button subtle" disabled={busy} onClick={() => void respond(false)}>{t("Decline", "拒绝")}</button>
      <button className="button primary" disabled={busy} onClick={() => void respond(true)}>{t("Accept", "接受")}</button>
    </div>
    {failure && <p className="inline-error" role="alert">{failure}</p>}
  </div>;
}

export function PrivateTargets({ people, close, start }: {
  people: User[]; close: () => void; start: (ids: string[]) => Promise<void>;
}) {
  const { remarks } = useContext(People);
  const [selected, setSelected] = useState<string[]>([]);
  const [failure, setFailure] = useState("");
  const [busy, setBusy] = useState(false);
  return <Dialog title={t("Invite to private chat", "邀请加入私密聊天")} close={close} closeDisabled={busy}>
    <fieldset className="dialog-contacts"><legend>{t("Group members", "群成员")}</legend>
      {people.map(person => <Choice key={person.id} disabled={busy} checked={selected.includes(person.id)}
        onChange={event => setSelected(previous => event.target.checked
          ? [...previous, person.id] : previous.filter(id => id !== person.id))}>
        <PersonAvatar user={person} /><span>{displayName(person, remarks)}</span>
      </Choice>)}
    </fieldset>
    {failure && <p className="inline-error" role="alert">{failure}</p>}
    <div className="dialog-actions">
      <button className="button subtle" disabled={busy} onClick={close}>{t("Cancel", "取消")}</button>
      <button className="button primary" disabled={busy || selected.length === 0} onClick={async () => {
        setFailure("");
        setBusy(true);
        try { await start(selected); }
        catch (error) { setFailure(errorMessage(error)); setBusy(false); }
      }}>{busy ? t("Sending…", "发送中…") : t("Send invitation", "发送邀请")}</button>
    </div>
  </Dialog>;
}

export { NearbyDevices } from "./nearby-devices";

export function PrivateChatView({ id, own, back, showCode, draft, setDraft, isContact, onClosed, switchMode }: {
  id: string; own: User; back: () => void; showCode: (id: string) => Promise<void>;
  draft: string; setDraft: (change: (draft: string) => string) => void; isContact: (id: string) => boolean;
  onClosed: (invalidated?: boolean) => void; switchMode?: () => void;
}) {
  const { remarks, open } = useContext(People);
  const messageMenu = useRowMenu<HTMLDivElement>();
  const inputId = useId();
  const [room, setRoom] = useState<PrivateSummary>();
  const [messages, setMessages] = useState<PrivateMessage[]>([]);
  const [pending, setPending] = useState<"send" | "code" | "end">();
  const busy = !!pending;
  const sendLabel = pending === "send" ? t("Sending…", "正在发送…") : t("Send private message", "发送私密消息");
  const [failure, setFailure] = useState("");
  const [connectionId, setConnectionId] = useState<string>();
  const marked = useRef<{ connection: string; through: number }>(undefined);
  const timeline = useRef<HTMLDivElement>(null);
  const latestAtOpen = useRef<number | undefined>(undefined);
  const [away, setAway] = useState(false);
  const nearBottom = useRef(true);
  const clearDraft = useRef(setDraft);
  clearDraft.current = setDraft;
  const closeRoom = useRef(onClosed);
  closeRoom.current = onClosed;
  const connected = room?.phase === "connected";
  const [previewReady, setPreviewReady] = useState(!windows);
  useEffect(() => {
    if (!windows) return;
    let current = true;
    void api.privatePreview(true).then(() => { if (current) setPreviewReady(true); })
      .catch(error => { if (current) setFailure(errorMessage(error)); });
    return () => {
      current = false;
      void api.privatePreview(false).catch(() => {});
    };
  }, []);

  useEffect(() => {
    let disposed = false;
    let timer: number | undefined;
    let after = 0;
    let connection: string | undefined;
    function finish() {
      disposed = true;
      setMessages([]);
      closeRoom.current(true);
    }
    async function poll() {
      try {
        let result = await api.viewPrivate(id, after);
        if (disposed) return;
        if (result.connection !== connection) {
          if (connection !== undefined) {
            result = await api.viewPrivate(id, 0);
            if (disposed) return;
          }
          connection = result.connection;
          setConnectionId(connection);
          after = 0;
          setMessages([]);
          if (!fullClient && latestAtOpen.current !== undefined) clearDraft.current(() => "");
          latestAtOpen.current = undefined;
        }
        const { messages: incoming, ...summary } = result;
        if (summary.phase === "ended" || summary.phase === "failed" || summary.phase === "missed") {
          finish();
          return;
        }
        setRoom(summary);
        if (summary.phase !== "connected" && !(fullClient && privateSessionActive(summary))) {
          setMessages([]);
          clearDraft.current(() => "");
        } else if (incoming.length) {
          after = incoming.at(-1)!.seq;
          setMessages(previous => [...previous, ...incoming].slice(-100));
        }
        if (summary.phase === "connected") latestAtOpen.current ??= incoming.at(-1)?.seq ?? 0;
      } catch {
        if (disposed) return;
        finish();
      } finally {
        if (!disposed) timer = window.setTimeout(poll, 300);
      }
    }
    void poll();
    return () => { disposed = true; window.clearTimeout(timer); };
  }, [id]);

  useLayoutEffect(() => {
    if (nearBottom.current && timeline.current) timeline.current.scrollTop = timeline.current.scrollHeight;
  }, [messages]);

  useEffect(() => {
    const last = messages.at(-1)?.seq;
    if (!connected || !connectionId || last === undefined) return;
    const connection = connectionId;
    const through = last;
    function readVisible() {
      if (away || document.hidden || !document.hasFocus() || !timeline.current?.getClientRects().length
          || document.querySelector("dialog[open]")) return;
      if (marked.current?.connection === connection && marked.current.through >= through) return;
      marked.current = { connection, through };
      void api.markPrivateRead(id, connection, through).catch(() => false).then(recorded => {
        if (!recorded && marked.current?.connection === connection && marked.current.through === through) marked.current = undefined;
      });
    }
    readVisible();
    window.addEventListener("focus", readVisible);
    document.addEventListener("visibilitychange", readVisible);
    return () => {
      window.removeEventListener("focus", readVisible);
      document.removeEventListener("visibilitychange", readVisible);
    };
  }, [away, connected, connectionId, id, messages]);

  async function act(kind: NonNullable<typeof pending>, action: () => Promise<void>) {
    if (busy) return;
    setPending(kind);
    setFailure("");
    try { await action(); }
    catch (error) { setFailure(errorMessage(error)); }
    finally { setPending(undefined); }
  }

  const people = room?.participants ?? [];
  const peer = connected && previewReady && !room.open && room.invited.length === 1 && people.length === 2
    ? people.find(person => person.id !== own.id) : undefined;
  const title = room ? privateTitle(room, own.id, remarks) : t("Private chat", "私密聊天");
  const viewProfile = t("View profile", "查看资料");
  const addContact = t("View profile or add contact", "查看资料或添加联系人");
  const oversized = new TextEncoder().encode(draft.trim()).length > 2048;
  let previousTime: number | undefined;
  function send(event: FormEvent) {
    event.preventDefault();
    const text = draft.trim();
    if (!text || oversized || !connected) return;
    void act("send", async () => {
      await api.sendPrivate(id, text);
      setDraft(previous => previous.trim() === text ? "" : previous);
    });
  }

  return <section className="chat-view private-chat" aria-label={t("Private chat", "私密聊天")}
    onCopy={event => {
      const selection = window.getSelection();
      const start = selection?.anchorNode;
      const bubble = (start instanceof Element ? start : start?.parentElement)?.closest(".rich-message");
      if (!bubble || !event.currentTarget.contains(bubble) || !bubble.contains(selection?.focusNode ?? null)) event.preventDefault();
    }} onCut={event => event.preventDefault()}
    onDragStart={event => event.preventDefault()} onDrop={event => event.preventDefault()}>
    <header className="chat-header">
      <button className="icon-button" onClick={back} aria-label={t("Return to chats", "返回聊天")}><ArrowLeft size={19} /></button>
      {switchMode
        ? <button className="icon-button private-ghost" type="button" aria-label={t("Switch to normal chat", "切换到普通聊天")}
          title={t("Switch to normal chat", "切换到普通聊天")} onClick={switchMode}><Ghost size={22} /></button>
        : <Ghost className="private-ghost" size={22} aria-hidden="true" />}
      <div className="chat-heading">
        <h2>{peer && open
          ? <button className="person-link" type="button" title={isContact(peer.id) ? viewProfile : addContact} onClick={() => open(peer)}>
              {!isContact(peer.id) && <UserPlus size={14} />}<span className="chat-title">{title}</span>
            </button>
          : <span className="chat-title" title={title}>{title}</span>}</h2>
        <span role="status">{t("Local network only", "仅限局域网")}
          {connected && t(" · Connection verified", " · 连接已验证")}
          {room?.open && t(" · QR access", " · 扫码加入")}</span>
      </div>
      {room?.open && room.hosted && <button className="icon-button" disabled={busy} title={t("Share private QR code", "分享私密聊天二维码")}
        aria-label={t("Share private QR code", "分享私密聊天二维码")} onClick={() => void act("code", () => showCode(id))}><QrCode size={20} /></button>}
      {room && room.phase !== "invited" && <button className="button subtle" disabled={busy} onClick={() => void act("end", async () => {
        await api.endPrivate(id);
        closeRoom.current();
      })}>{pending === "end" ? t("Ending…", "正在结束…") : t("End private chat", "结束私密聊天")}</button>}
    </header>
    {previewReady && connected ? <>
      {!peer && <div className="private-people" aria-label={t("Current participants", "当前参与者")}>
        {people.map(person => <button className="person-link" key={person.id} onClick={() => open?.(person)}
          title={person.id !== own.id && !isContact(person.id) ? addContact : viewProfile}>
          {person.id !== own.id && !isContact(person.id) && <UserPlus size={14} />}{displayName(person, remarks)}
        </button>)}
      </div>}
      <div className="timeline-wrap"><div className="timeline" ref={timeline} role="log" aria-label={t("Private messages", "私密消息")} onScroll={event => {
        const element = event.currentTarget;
        nearBottom.current = element.scrollHeight - element.scrollTop - element.clientHeight < 100;
        setAway(!nearBottom.current);
      }}>
        {messages.map(message => {
          const mine = message.sender.id === own.id;
          const group = startsTimeGroup(message.created_at, previousTime);
          previousTime = message.created_at;
          const avatar = <Avatar seed={message.sender.id} gender={message.sender.gender} name={displayName(message.sender, remarks)} />;
          return <Fragment key={message.seq}>
            {group && <div className="day-divider"><ChatTime value={message.created_at} /></div>}
            <div className={"message-row" + (mine ? " mine" : "") + (message.seq > (latestAtOpen.current ?? 0) ? " message-arrival" : "")}
              tabIndex={0} aria-haspopup="menu" {...messageMenu(anchor => {
                const selection = window.getSelection();
                const text = anchor.contains(selection?.anchorNode ?? null) && anchor.contains(selection?.focusNode ?? null)
                  ? selection?.toString() || message.text : message.text;
                return [{
                  label: t("Copy", "复制"), icon: <Copy size={15} />,
                  action: () => { void copyText(text).catch(error => setFailure(errorMessage(error))); },
                }];
              })}>
              {!mine && avatar}
              <div className="message-body">
                {!mine && message.sender.id !== peer?.id && <span className="message-author">{displayName(message.sender, remarks)}</span>}
                <RichMessage text={message.text} privateRoom />
              </div>
              {mine && avatar}
            </div>
          </Fragment>;
        })}
      </div>{away && <LatestJump viewport={timeline} onReachEnd={() => {
        nearBottom.current = true;
        setAway(false);
      }} />}</div>
      <form className="composer" onSubmit={send}>
        {(failure || oversized) && <p className="inline-error" role="alert">
          {oversized ? t("Private message too long. Split it into shorter messages.", "私密消息太长，请分开发送。") : failure}
        </p>}
        <ComposerInput variant="private" id={inputId} label={t("Private message", "私密消息")}
          value={draft} onChange={event => { const value = event.target.value; setDraft(() => value); }}
          sendLabel={sendLabel} sending={pending === "send"} sendDisabled={busy || !draft.trim() || oversized} />
      </form>
    </> : <div className="private-status" aria-live="polite">
      {room?.phase === "invited" ? <InvitePrompt key={room.id} room={room} /> : <Blank
        icon={<Ghost size={26} />} title={room?.open && room.hosted && room.phase === "waiting" ? t("Waiting for a QR scan", "等待扫码")
          : room ? privatePhaseLabel(room.phase) : t("Opening private chat", "正在打开私密聊天")}>
        {failure && <p className="inline-error" role="alert">{failure}</p>}
      </Blank>}
    </div>}
  </section>;
}

export function privateTitle(room: PrivateSummary, own: string, remarks: Directory["remarks"]) {
  if (room.open) return t("Private QR chat", "扫码私密聊天");
  const others = [room.host, ...room.invited].filter(person => person.id !== own);
  return others.length ? others.map(person => displayName(person, remarks)).join(", ") : t("Private chat", "私密聊天");
}
