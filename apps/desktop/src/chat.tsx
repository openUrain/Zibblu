import { ComposerInput, useClipboardFileCheck } from "./composer-input";
import { FloatingField } from "./floating-field";
import {
  ArrowLeft, BellOff, Clock, Check, CheckCheck, ChevronLeft, ChevronRight, CircleAlert, Copy, Download, FolderOpen, Ghost, LockKeyhole,
  LogOut, MessageCircle, MoreHorizontal, Paperclip, Pin, Play, Plus, QrCode, Radar, Reply, RotateCcw, ScanLine, Search, Share, Trash2, Undo2, Upload, UserRoundPlus, X,
} from "./icons";
import { Fragment, useCallback, useContext, useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import type { FormEvent, KeyboardEvent, ReactNode } from "react";
import { ai, assistantMention, builtinAssistantId, managed, providerBrand } from "./ai-api";
import { listen } from "@tauri-apps/api/event";
import { useAiTerms } from "./ai-terms";
import type { AiReply, Assistant } from "./ai-api";
import type { ChatAiHistory } from "./chat-ai-history";
import { AiHistoryNotice, AiJobBubble, AiPromptBubble, AiRequest, AiSources, AssistantMenu, builtinAssistantName, ProviderLogo, selectedText, ShareAiReply, useAiMessageMenu } from "./ai";
import { buildChatContextMenu, chatSearchKey, sortConversationsForDisplay } from "./chat-list-menu";
import { PreviewWait } from "./preview-wait";
import { useDelayedStatus } from "./use-delayed-status";
import { api, errorMessage, fileExpired, isSourceChanged } from "./api";
import type { Conversation, Draft, DraftAttachment, Message, MessageReceipt, Page, PrivateSummary, Transfer, User } from "./api";
import { canPreview, mediaKind, MAX_IMAGE_BYTES } from "./attachment-media";
import { Avatar, Blank, Brand, Dialog, GroupAvatar, People, PersonAvatar, SegmentedControl, ServerClockOffset, chatName, displayName, ChatTime, fullTimeLabel, startsTimeGroup, usePage } from "./common";
import { captureMenuTarget, clearMessageSelectionOnBlank, copyText, useEditMenu, useMenu, useMenuAnchor, useRowMenu } from "./context-menu";
import { deriveDraftPreview } from "./draft-preview";
import { decimalSize, splitFileName } from "./file-labels";
import { FileIcon, FilesView, TransferList, transferPercent, saveFileItem, useAttachmentActions } from "./files";
import { ChatAttachment, MediaHistory, MediaViewer } from "./chat-media";
import { exclusivePrivateRoom, privatePhaseLabel, privateTitle } from "./private-chat";
import { RichMessage } from "./rich-message";
import { conversationSummary, messageSummary } from "./rich-markdown";
import { phone, useMobileBack } from "./ios";
import { desktop, fullClient, mobile } from "./platform";
import { actions as actionLabels, appLanguage, t } from "./locale";
import { ShareQr } from "./qr";
import type { SharedCode } from "./qr";
import { windows } from "./window-chrome";
import { WorkspaceSearchField } from "./workspace-search";
import { LatestJump, UnreadJump } from "./timeline-jumps";
import { type ChatHistoryCache, historyVersion } from "./chat-history-cache";

type ChatPage = "details" | "search";

function chatPreview(chat: Conversation) {
  if (!chat.preview) return t("New conversation", "新会话");
  if (fullClient && chat.preview_attachment_kind) {
    const kind = mediaKind({ kind: chat.preview_attachment_kind, name: chat.preview });
    if (kind === "image") return t("[Image]", "[图片]");
    if (kind === "video") return t("[Video]", "[视频]");
    return chat.preview;
  }
  return conversationSummary(chat.preview);
}

export function ChatList({ chats, drafts, own, selected, open, newChat, addContact, rooms, activePrivate, openPrivate, createQr, scan, openNearby,
  pickContact, onPin, onToggleRead, onMute, onPopout, onHide, onDelete }: {
  chats: Conversation[]; drafts: Record<string, Draft>; own: User; selected?: string; open: (id: string, page?: ChatPage) => void; newChat: () => void;
  addContact: () => void;
  pickContact?: () => void;
  rooms: PrivateSummary[]; activePrivate?: string; openPrivate: (id: string) => void; createQr: () => void;
  scan: () => void; openNearby: () => void;
  onPin: (id: string, pinned: boolean) => void;
  onToggleRead: (id: string, unread: boolean) => void;
  onMute: (id: string, muted: boolean) => void;
  onPopout: (id: string) => void;
  onHide: (id: string) => void;
  onDelete: (chat: Conversation) => void;
}) {
  const { remarks, open: showPerson } = useContext(People);
  const menu = useRowMenu();
  const openMenu = useMenu();
  const anchor = useMenuAnchor();
  const plus = useRef<HTMLButtonElement>(null);
  const searchInput = useRef<HTMLInputElement>(null);
  const resultsId = useId();
  const [search, setSearch] = useState("");
  const query = search.trim().toLocaleLowerCase();
  const ordered = sortConversationsForDisplay(chats);
  const filtered = ordered.filter(chat => (chat.id === builtinAssistantId ? builtinAssistantName(remarks[chat.id]) : chatName(chat, own.id, remarks)).toLocaleLowerCase().includes(query));
  const paired = rooms.find(room => room.id === activePrivate)?.conversation;
  const standalone = query ? [] : rooms.filter(room => !chats.some(chat => chat.id === room.conversation));
  function navigateMatches(event: KeyboardEvent<HTMLElement>) {
    if (!query || event.defaultPrevented || !["Enter", "Escape", "ArrowDown", "ArrowUp"].includes(event.key)) return;
    const rows = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>(".conversation-row"));
    const index = rows.findIndex(row => row === event.target);
    if (index < 0 && event.target !== searchInput.current) return;
    const action = chatSearchKey(event.nativeEvent, rows.length, index);
    if (action === undefined) return;
    event.preventDefault();
    if (action === "open") open(filtered[0].id);
    else if (action === "clear" || action < 0) {
      if (action === "clear") setSearch("");
      searchInput.current?.focus();
    } else rows[action].focus();
  }
  const add = <button className="icon-button new-conversation" type="button" ref={plus}
    aria-label={t("New chat or add friends", "发起聊天或添加朋友")} title={t("New chat or add friends", "发起聊天或添加朋友")} aria-haspopup="menu" aria-expanded={!!anchor && anchor === plus.current}
    onClick={event => openMenu(event.currentTarget, [
      { label: t("New conversation", "新建会话"), icon: <MessageCircle size={18} />, action: newChat },
      ...(phone ? [{ label: t("Scan QR code", "扫一扫"), icon: <ScanLine size={18} />, action: scan }] : []),
      { label: t("Add friend", "添加朋友"), icon: <UserRoundPlus size={18} />, action: addContact },
      { label: t("Private chat QR code", "私密聊天二维码"), icon: <QrCode size={18} />, divider: true, action: createQr },
      { label: t("Nearby", "附近设备"), icon: <Radar size={18} />, action: openNearby },
    ])}><Plus size={22} /></button>;
  return <aside className="chat-list" onKeyDown={navigateMatches}>
    {mobile && <header className="chat-list-title"><h1>{t("Chats", "聊天")}</h1>{add}</header>}
    <div className="chat-list-head" role="search">
      <WorkspaceSearchField ref={searchInput} aria-controls={resultsId} label={t("Search conversations", "搜索会话")} otherIconSize={18}
        value={search} onChange={event => setSearch(event.target.value)} />
      {!mobile && add}
    </div>
    <div className="chat-rows" id={resultsId}>
      {filtered.map(chat => {
        const privateRoom = exclusivePrivateRoom(rooms, chat);
        const mutedUnread = !privateRoom && chat.muted && (chat.unread > 0 || chat.manual_unread);
        const builtin = chat.id === builtinAssistantId;
        const name = builtin ? builtinAssistantName(remarks[chat.id]) : chatName(chat, own.id, remarks);
        const peer = chat.members.find(user => user.id !== own.id);
        const draftPreview = paired === chat.id ? undefined : deriveDraftPreview(drafts[chat.id]);
        const rowMenu = privateRoom ? undefined : menu(buildChatContextMenu(chat, {
          desktop,
          onPin: pinned => onPin(chat.id, pinned),
          onRead: unread => onToggleRead(chat.id, unread),
          onMute: muted => onMute(chat.id, muted),
          onPopout: () => onPopout(chat.id),
          onHide: () => onHide(chat.id),
          onDelete: () => onDelete(chat),
        }));
        return <div className="conversation-entry" key={chat.id}><button type="button"
          className={"chat-row conversation-row" + (chat.id === selected ? " selected" : "") + (chat.pinned ? " pinned" : "")
            + (privateRoom ? " conversation-private" : "")}
          {...rowMenu}
          aria-current={chat.id === selected ? "true" : undefined} onClick={() => open(chat.id)}>
          <span className="chat-avatar-slot">
            {builtin ? <Brand avatar />
              : chat.title ? <GroupAvatar chat={chat} />
                : peer ? <PersonAvatar user={peer} /> : <Avatar name={name} />}
            {mutedUnread && <span className="unread-dot" aria-hidden="true" />}
          </span>
          <span className="chat-row-text"><strong title={name}>{name}</strong><small>{privateRoom
            ? privateRoom.phase === "connected" ? t("Private chat", "私密聊天") : privatePhaseLabel(privateRoom.phase)
            : paired === chat.id
            ? t("Private chat", "私密聊天")
            : draftPreview ? <><span className="draft-prefix">{draftPreview.prefix}</span>{" "}{draftPreview.body}</>
              : chatPreview(chat)}</small></span>
          <span className="chat-row-status">{chat.activity_at > 0 && <ChatTime value={chat.activity_at} />}
            <span className="chat-row-badges">
              {chat.muted && <BellOff size={13} className="chat-muted-icon" aria-label={t("Muted", "消息免打扰")} />}
              {chat.pinned && <Pin size={12} className="chat-pinned-icon" aria-label={t("Pinned", "已置顶")} />}
              {privateRoom ? <>
                <LockKeyhole size={13} aria-label={t("Private chat", "私密聊天")} />
                {privateRoom.unread && <span className="unread-dot" role="img" aria-label={t("Unread private messages", "私密消息未读")} />}
              </> : mutedUnread ? <span className="sr-only">{chat.unread > 0
                ? t(`${chat.unread} unread messages`, `${chat.unread} 条未读消息`) : t("Marked unread", "标为未读")}</span>
                : chat.unread > 0 ? <span className="unread-count">
                <span aria-hidden="true">{chat.unread > 99 ? "99+" : chat.unread}</span>
                <span className="sr-only">{t(`${chat.unread} unread messages`, `${chat.unread} 条未读消息`)}</span>
              </span> : chat.manual_unread ? <span className="unread-dot" role="img" aria-label={t("Marked unread", "标为未读")} title={t("Unread", "未读")} /> : null}
            </span>
          </span>
        </button>
          {desktop && !chat.title && peer && <button type="button" className="conversation-avatar" {...rowMenu}
            aria-label={t("View profile", "查看资料") + " " + name} onClick={() => showPerson?.(peer)} />}
        </div>;
      })}
      {filtered.length === 0 && (query
        ? <p className="list-empty muted" role="status">{t("No chats found", "未找到聊天")}</p>
        : !standalone.length && <Blank icon={<MessageCircle size={24} />} title={t("No chats yet", "暂无会话")}>
          <button className="button primary" type="button" onClick={pickContact ?? addContact}>
            {pickContact ? t("Choose a contact", "选择联系人") : t("Add friend", "添加朋友")}
          </button>
        </Blank>)}
      {standalone.length > 0 && <div className="private-rows" aria-label={t("Private chats", "私密聊天")}>
        <h2>{t("Private chats", "私密聊天")}</h2>
        {standalone.map(room => <button key={room.id} className={"chat-row" + (room.id === activePrivate ? " selected" : "")}
          aria-current={room.id === activePrivate ? "true" : undefined} onClick={() => openPrivate(room.id)}>
          <Ghost size={20} className="private-ghost" />
          <span className="chat-row-text"><strong>{privateTitle(room, own.id, remarks)}</strong><small>
            {room.phase === "waiting" && room.open ? t("Waiting for someone to scan", "等待对方扫码") : privatePhaseLabel(room.phase)}
          </small></span>
        </button>)}
      </div>}
    </div>
  </aside>;
}

type ChatAssistants = ChatAiHistory & {
  assistants: Assistant[]; settings: () => void;
  loadingAssistants: boolean; retryAssistants?: () => void;
  cancelJob: (jobId: string) => void;
  dismissJob: (jobId: string) => void;
  dismiss: (id: string) => void;
};

type ChatDraft = {
  draft: Draft; setDraft: (change: (draft: Draft) => Draft) => void;
  sending: boolean; beginSending: () => boolean; endSending: () => void;
};

function DrawerAction({ icon, children, onClick, className = "", next = true, busy }: {
  icon: ReactNode; children: ReactNode; onClick: (button: HTMLButtonElement) => void; className?: string; next?: boolean; busy?: boolean;
}) {
  return <button type="button" className={`drawer-action ${className}`} aria-disabled={busy || undefined}
    onClick={event => { if (!busy) onClick(event.currentTarget); }}>
    {icon}<span className="drawer-label">{children}</span>
    {next && <ChevronRight className="drawer-chevron" size={16} aria-hidden="true" />}
  </button>;
}

export function ChatView({ chat, own, server, revision, latestAiSeq, recalled, transfers, changed, refresh, back, pickAttachments, pasteFiles, openPrivate, aiChat,
  hidden, hide, removeHistory, readReceipts, draft, setDraft, sending, beginSending, endSending, profileOpen, paneVisible, requested, historyCache, privateRoom, standalone, sourceFocus }: {
  chat: Conversation; own: User; server: string; revision: number; latestAiSeq: number; recalled: ReadonlySet<number>; transfers: Transfer[]; changed: () => void;
  refresh: () => Promise<void>; back: () => void; pickAttachments: (kind: "file" | "folder") => Promise<void>; pasteFiles: () => Promise<boolean>; openPrivate: () => void;
  aiChat: ChatAssistants; hidden: ReadonlySet<number>; hide: (seq: number) => Promise<void>; removeHistory: (entire: boolean) => Promise<void>; readReceipts: boolean;
  profileOpen: boolean; paneVisible: boolean;
  requested?: { page: ChatPage };
  historyCache: ChatHistoryCache;
  privateRoom?: PrivateSummary;
  standalone?: boolean;
  sourceFocus?: { seq: number };
} & ChatDraft) {
  const [drawer, setDrawer] = useState(false);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [media, setMedia] = useState<Message>();
  const [mediaError, setMediaError] = useState("");
  const [clearHistoryOpen, setClearHistoryOpen] = useState(false);
  const [historyBusy, setHistoryBusy] = useState(false);
  const [historyError, setHistoryError] = useState("");
  const [leave, setLeave] = useState(false);
  const [leaving, setLeaving] = useState(false);
  const [leaveError, setLeaveError] = useState("");
  const [invite, setInvite] = useState<SharedCode>();
  const [invitePending, setInvitePending] = useState(false);
  const [inviteError, setInviteError] = useState("");
  const wantInvite = useRef(false);
  const { remarks, open } = useContext(People);
  const name = chatName(chat, own.id, remarks);
  const count = new Intl.NumberFormat(appLanguage()).format(chat.members.length);
  const memberCount = t(` (${count})`, `（${count}）`);
  const heading = chat.title ? name + memberCount : name;
  const details = chat.title ? t("Group details", "群聊信息") : t("Conversation details", "聊天信息");
  const privateAction = privateRoom?.phase === "invited" ? t("Review private invitation", "查看私密聊天邀请")
    : privateRoom?.unread ? t("Open private chat, unread messages", "打开私密聊天（有未读消息）") : t("Open private chat", "发起私密聊天");
  const peer = chat.title ? undefined : chat.members.find(user => user.id !== own.id);
  const groupMember = !!chat.title && chat.members.some(member => member.id === own.id);
  const detailsButton = useRef<HTMLButtonElement>(null);
  const drawerReturn = useRef<HTMLButtonElement>(null);
  const secondaryOpen = profileOpen || historyOpen || leave || clearHistoryOpen;
  const detailsVisible = drawer && (desktop || !secondaryOpen);
  function openMedia(message: Message) {
    setMediaError("");
    const file = message.attachment;
    if (desktop && file && mediaKind(file) && canPreview(file)) {
      setMedia(undefined);
      setHistoryOpen(false);
      void api.openImage(file.id).catch(error => setMediaError(errorMessage(error)));
    } else {
      setMedia(message);
    }
  }

  useLayoutEffect(() => {
    if (!sourceFocus) return;
    setHistoryOpen(false);
    setDrawer(false);
  }, [sourceFocus]);

  useEffect(() => {
    if (requested?.page === "details") setDrawer(true);
    if (requested?.page === "search") setHistoryOpen(true);
  }, [requested]);

  useLayoutEffect(() => {
    if (detailsVisible && !secondaryOpen) drawerReturn.current?.focus({ preventScroll: true });
    if (!drawer || secondaryOpen) wantInvite.current = false;
  }, [drawer, detailsVisible, secondaryOpen]);

  useEffect(() => {
    if (!desktop || !detailsVisible || secondaryOpen) return;
    function dismissOutside(event: PointerEvent) {
      if (document.querySelector("dialog:modal") || !(event.target instanceof Element)) return;
      if (detailsButton.current?.contains(event.target) || event.target.closest(".conversation-drawer")) return;
      drawerReturn.current = null;
      setDrawer(false);
    }
    document.addEventListener("pointerdown", dismissOutside, true);
    return () => document.removeEventListener("pointerdown", dismissOutside, true);
  }, [detailsVisible, secondaryOpen]);

  function closeDrawer() {
    drawerReturn.current = null;
    setDrawer(false);
    if (desktop) detailsButton.current?.focus({ preventScroll: true });
  }

  function fromDrawer(button: HTMLButtonElement, action: () => void) {
    drawerReturn.current = button;
    action();
  }

  async function showGroupInvite() {
    wantInvite.current = true;
    setInvitePending(true);
    setInviteError("");
    try {
      const code = await api.groupInvite(chat.id);
      if (wantInvite.current) setInvite({ kind: "group", name, value: code.code, expiresAt: code.expires_at });
    } catch (error) {
      if (wantInvite.current) setInviteError(errorMessage(error));
    } finally {
      setInvitePending(false);
    }
  }

  function keepDrawerFocus(event: KeyboardEvent<HTMLDialogElement>) {
    if (desktop && event.key === "Escape") {
      event.preventDefault();
      closeDrawer();
      return;
    }
    if (event.key !== "Tab") return;
    const buttons = event.currentTarget.querySelectorAll<HTMLButtonElement>("button:not(:disabled)");
    const first = buttons[0];
    const last = buttons[buttons.length - 1];
    if (document.activeElement === (event.shiftKey ? first : last)) {
      event.preventDefault();
      (event.shiftKey ? last : first).focus();
    }
  }

  return <section className="chat-view" aria-label={heading}
    aria-keyshortcuts={desktop ? "Control+f" : undefined}
    onKeyDown={event => {
      if (!desktop || event.defaultPrevented || event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229
        || !event.ctrlKey || event.altKey || event.metaKey || event.shiftKey || event.key.toLowerCase() !== "f"
        || document.querySelector("dialog:modal")) return;
      event.preventDefault();
      setHistoryOpen(true);
    }}>
    <header className="chat-header">
      <button className="icon-button mobile-back" onClick={() => { closeDrawer(); back(); }} aria-label={t("Back to chats", "返回聊天列表")}><ArrowLeft size={20} /></button>
      <div className="chat-heading"><h2>{peer && open
        ? <button className="person-link" type="button" title={name} onClick={() => open(peer)}>
            <PersonAvatar user={peer} /><span className="chat-title">{name}</span>
          </button>
        : <>{chat.title && <GroupAvatar chat={chat} />}<span className="chat-title" title={name}>{name}</span>
            {chat.title && <span className="chat-member-count">{memberCount}</span>}</>}</h2></div>
      {!standalone && <button className="icon-button" aria-label={privateAction} title={privateAction} onClick={openPrivate}>
        <span className="rail-icon"><Ghost size={23} />
          {(privateRoom?.unread || privateRoom?.phase === "invited") && <span className="rail-dot" aria-hidden="true" />}
        </span>
      </button>}
      <button className="icon-button" ref={detailsButton} aria-label={details}
        title={details} aria-haspopup="dialog" aria-expanded={detailsVisible}
        onClick={event => {
          if (detailsVisible) closeDrawer();
          else { event.currentTarget.focus(); setDrawer(true); }
        }}><MoreHorizontal size={25} /></button>
    </header>
    {mediaError && <p className="inline-error" role="alert">{mediaError}</p>}
    <div className="chat-content">
      <div className="chat-messages">
        <ChatMessages chat={chat} own={own} revision={revision} latestAiSeq={latestAiSeq} recalled={recalled} transfers={transfers}
          visible={!profileOpen && paneVisible} changed={changed} refresh={refresh} pickAttachments={pickAttachments} pasteFiles={pasteFiles} aiChat={aiChat} openMedia={openMedia} sourceFocus={sourceFocus}
          {...{ hidden, hide, readReceipts, draft, setDraft, sending, beginSending, endSending, historyCache }} />
      </div>
      {(desktop || detailsVisible) && <Dialog mobilePage title={details} className="conversation-drawer"
        modal={!desktop} visible={detailsVisible} close={closeDrawer} onKeyDown={keepDrawerFocus}>
        {chat.title ? <div className="drawer-identity"><GroupAvatar chat={chat} large /><strong>{name}</strong></div>
          : peer && open && <DrawerAction className="drawer-identity" icon={<PersonAvatar user={peer} large />}
            onClick={button => fromDrawer(button, () => open(peer))}>
            <strong>{name}</strong><small>{t("View profile", "查看资料")}</small>
          </DrawerAction>}
        {chat.title && <section className="drawer-members">
          <h3>{t("Members", "群成员")} <small>{count}</small></h3>
          <ul>{chat.members.map(member => <li key={member.id}>
            {open ? <DrawerAction icon={<PersonAvatar user={member} />}
              onClick={button => fromDrawer(button, () => open(member))}>{displayName(member, remarks)}</DrawerAction>
              : <><PersonAvatar user={member} /> {displayName(member, remarks)}</>}
          </li>)}</ul>
          {groupMember && <DrawerAction icon={<QrCode size={20} />} busy={invitePending} onClick={() => void showGroupInvite()}>
            {invitePending ? t("Generating QR code…", "正在生成二维码…") : t("Group invite QR code", "群邀请二维码")}
          </DrawerAction>}
          {inviteError && <p className="inline-error" role="alert">{inviteError}</p>}
        </section>}
        <div className="drawer-actions">
          <DrawerAction icon={<Search size={20} />} onClick={button => fromDrawer(button, () => setHistoryOpen(true))}>
            {t("Search chat", "查找聊天内容")}
            <small>{t("Messages, photos, videos and files", "消息、图片、视频和文件")}</small>
          </DrawerAction>
        </div>
        <div className="drawer-actions">
          <DrawerAction className="danger" icon={<Trash2 size={20} />} next={false} busy={sending}
            onClick={button => fromDrawer(button, () => { setHistoryError(""); setClearHistoryOpen(true); })}>
            {t("Clear chat history", "清空聊天记录")}
          </DrawerAction>
        </div>
        {groupMember && <div className="drawer-actions">
          <DrawerAction className="danger" icon={<LogOut size={20} />} next={false} onClick={button => fromDrawer(button, () => {
            setLeaveError(""); setLeave(true);
          })}>{t("Leave group", "退出群聊")}</DrawerAction>
        </div>}
      </Dialog>}
    </div>
    {invite && <ShareQr code={invite} server={server} close={() => setInvite(undefined)} />}
    {clearHistoryOpen && <Dialog title={t("Clear chat history", "清空聊天记录")}
      close={() => setClearHistoryOpen(false)} closeDisabled={historyBusy}>
      <p>{t("Clear this chat on this device? Pending messages and files will still be sent.", "清空本机聊天记录？待发消息和文件仍会继续发送。")}</p>
      {historyError && <p className="inline-error" role="alert">{historyError}</p>}
      <div className="dialog-actions">
        <button className="button subtle" disabled={historyBusy} onClick={() => setClearHistoryOpen(false)}>{t("Cancel", "取消")}</button>
        <button className="button danger" disabled={historyBusy || sending} onClick={async () => {
          setHistoryBusy(true);
          try {
            await removeHistory(false);
            setMedia(undefined); setHistoryOpen(false);
            setClearHistoryOpen(false); setDrawer(false);
          } catch (error) { setHistoryError(errorMessage(error)); }
          finally { setHistoryBusy(false); }
        }}>{t("Clear", "清空")}</button>
      </div>
    </Dialog>}
    {leave && <Dialog title={t("Leave group", "退出群聊")} close={() => setLeave(false)} closeDisabled={leaving}>
      <p>{t(`You’ll stop receiving messages from ${name}.`, `退出后将不再收到「${name}」的消息。`)}</p>
      {leaveError && <p className="inline-error" role="alert">{leaveError}</p>}
      <div className="dialog-actions">
        <button className="button subtle" disabled={leaving} onClick={() => setLeave(false)}>{t("Cancel", "取消")}</button>
        <button className="button danger" disabled={leaving} onClick={async () => {
          setLeaving(true);
          try { await api.leaveGroup(chat.id); await refresh(); setLeave(false); back(); }
          catch (error) { setLeaveError(errorMessage(error)); }
          finally { setLeaving(false); }
        }}>{t("Leave group", "退出群聊")}</button>
      </div>
    </Dialog>}
    {historyOpen && <ChatSearch conversation={chat.id} {...{ revision, latestAiSeq, recalled, hidden, transfers, changed }}
      openMedia={openMedia} close={() => setHistoryOpen(false)} />}
    {media && <MediaViewer message={media} conversation={chat.id} {...{ revision, recalled, hidden, transfers }}
      open={openMedia} close={() => setMedia(undefined)} onChanged={changed} />}
  </section>;
}

function ChatSearch({ conversation, revision, latestAiSeq, recalled, hidden, openMedia, close, transfers, changed }: {
  conversation: string; revision: number; latestAiSeq: number; recalled: ReadonlySet<number>; hidden: ReadonlySet<number>; close: () => void;
  openMedia: (message: Message) => void; transfers: Transfer[]; changed: () => void;
}) {
  const [query, setQuery] = useState("");
  const [search, setSearch] = useState("");
  const [tab, setTab] = useState<"text" | "media" | "files">("text");
  const input = useRef<HTMLInputElement>(null);
  useLayoutEffect(() => { if (desktop) input.current?.focus(); }, []);
  return <Dialog title={t("Search chat", "查找聊天内容")} className="chat-history-dialog" mobilePage close={close}>
    <SegmentedControl
      label={t("Search chat by", "按类型查找")}
      value={tab}
      onChange={setTab}
      options={[
        { value: "text", label: t("Messages", "消息") },
        { value: "media", label: t("Photos and videos", "图片与视频") },
        { value: "files", label: t("Files", "文件") },
      ]}
    />
    {tab === "media" ? <MediaHistory {...{ conversation, revision, recalled, hidden, transfers }} open={openMedia} onChanged={changed} />
      : tab === "files" ? <FilesView conversation={conversation} transfers={transfers} revision={revision} recalled={recalled} hidden={hidden} onChanged={changed} />
      : <>
      <form className="chat-search" onSubmit={event => { event.preventDefault(); setSearch(query.trim()); }}>
        <FloatingField fieldClass="search" ref={input} type="search" label={t("Search messages", "搜索消息")} prefixIcon={<Search size={16} />} value={query}
          onChange={event => { setQuery(event.target.value); setSearch(""); }} autoFocus />
        <button className="button primary" type="submit" disabled={!query.trim()}>{t("Search", "搜索")}</button>
      </form>
      {search && <SearchResults key={search} {...{ conversation, search, revision, latestAiSeq, recalled, hidden }} />}
    </>}
  </Dialog>;
}

function searchExcerpt(message: Message, search: string) {
  if (!message.text) return null;
  const summary = messageSummary(message.text, message);
  const term = search.toLocaleLowerCase();
  // The match may be beyond the normal preview or inside a code block.
  for (const text of [summary, message.text]) {
    const start = text.toLocaleLowerCase().indexOf(term);
    if (start < 0) continue;
    const match = text.slice(start, start + search.length);
    if (match.toLocaleLowerCase() !== term) continue;
    const end = start + match.length;
    const leading = 48, trailing = 80;
    // Read one extra code point on each side, allowing for UTF-16 pairs.
    const before = Array.from(text.slice(Math.max(0, start - 2 * (leading + 1)), start));
    const after = Array.from(text.slice(end, end + 2 * (trailing + 1)));
    return <>{before.length > leading && "…"}{before.slice(-leading).join("")}<mark>{match}</mark>
      {after.slice(0, trailing).join("")}{after.length > trailing && "…"}</>;
  }
  return summary;
}

function SearchResults({ conversation, search, revision, latestAiSeq, recalled, hidden }: {
  conversation: string; search: string; revision: number; latestAiSeq: number; recalled: ReadonlySet<number>; hidden: ReadonlySet<number>;
}) {
  const read = useCallback((before?: number) => api.messages(conversation, before, search), [conversation, search]);
  const { remarks } = useContext(People);
  const { page, failure, loading, older } = usePage(read, revision, recalled, false, latestAiSeq, hidden);
  return <div className="chat-search-results">
    {failure && <p className="inline-error" role="alert">{failure}</p>}
    {!page && !failure && <p className="muted" role="status">{t("Searching…", "正在搜索…")}</p>}
    {page?.items.length === 0 && <p className="muted" role="status">{t("No messages found", "未找到消息")}</p>}
    {page?.items.map(message => <article key={message.seq}>
      <small>{message.ai_provider ? <ProviderLogo provider={message.ai_provider} /> : displayName(message.sender, remarks)}
        {" · "}{fullTimeLabel(message.created_at)}</small>
      <p>{searchExcerpt(message, search)}</p>
    </article>)}
    {page?.has_more && <button className="button subtle" disabled={loading} onClick={() => void older()}>{t("Older results", "更早的结果")}</button>}
  </div>;
}

function ChatMessages({ chat, own, revision, latestAiSeq, recalled, transfers, visible, changed, refresh, pickAttachments, pasteFiles, aiChat,
  hidden, hide, readReceipts, draft, setDraft, sending, beginSending, endSending, openMedia, historyCache, sourceFocus }: {
  chat: Conversation; own: User; revision: number; latestAiSeq: number; recalled: ReadonlySet<number>; transfers: Transfer[]; changed: () => void;
  refresh: () => Promise<void>; pickAttachments: (kind: "file" | "folder") => Promise<void>; pasteFiles: () => Promise<boolean>; aiChat: ChatAssistants;
  hidden: ReadonlySet<number>; hide: (seq: number) => Promise<void>; readReceipts: boolean; visible: boolean;
  historyCache: ChatHistoryCache;
  openMedia: (message: Message) => void;
  sourceFocus?: { seq: number };
} & ChatDraft) {
  const read = useCallback((before?: number) => api.messages(chat.id, before),
    [chat.id, chat.joined_after]);
  const clockOffset = useContext(ServerClockOffset);
  const version = historyVersion(revision, chat);
  const cached = historyCache.get(chat.id, version);
  // Track the incoming head of the completed local read. Unrelated directory updates
  // cannot starve this chat or cause a newly arrived message to be marked early.
  const [loadedHead, setLoadedHead] = useState(0);
  const savePage = useCallback((page: Page) => {
    historyCache.save(chat.id, version, page);
    setLoadedHead(chat.latest_seq);
  }, [chat.id, chat.latest_seq, version, historyCache]);
  const { page, failure, loading, older, expandOlder, newestAtOpen, loadedRevision } =
    usePage(read, revision, recalled, true, latestAiSeq, hidden, false, cached, savePage);
  // Wait only on entry. The first bottom anchor must include both local histories.
  const [entered, setEntered] = useState(false);
  const hasCurrentPage = page && (cached || loadedRevision !== undefined);
  const ready = entered || (aiChat.ready && !!(failure || hasCurrentPage));
  useEffect(() => { if (ready) setEntered(true); }, [ready]);
  const [openedAt] = useState(Date.now);
  const { remarks, open } = useContext(People);
  const viewport = useRef<HTMLDivElement>(null);
  const nearBottom = useRef(true);
  const [away, setAway] = useState(false);
  const [recallError, setRecallError] = useState("");
  const [recalling, setRecalling] = useState<number>();
  const [sharingReply, setSharingReply] = useState<AiReply>();
  const [removeReply, setRemoveReply] = useState<string>();
  const shareLabel = t("Share this reply…", "分享这条回复…");
  const removeLabel = t("Delete this reply on this device", "仅从本机删除这条回复");
  const [localSource, setLocalSource] = useState<{ seq: number }>();
  const focus = localSource ?? sourceFocus;
  const [located, setLocated] = useState<{ focus: { seq: number }; message: Message }>();
  const sourceRow = useRef<HTMLDivElement>(null);
  const appliedFocus = useRef<{ seq: number }>(undefined);
  const sourceMessage = located?.focus === focus && located && !hidden.has(located.message.seq)
    && !recalled.has(located.message.seq) ? located.message : undefined;
  const reportSource = () => setRecallError(t("Source unavailable.", "来源不可用。"));
  const privateMenu = useAiMessageMenu(error => setRecallError(errorMessage(error)));

  useEffect(() => {
    setLocalSource(undefined);
  }, [sourceFocus]);

  useEffect(() => {
    if (!focus) return;
    let current = true;
    void ai.locateSource(chat.id, focus.seq).then(message => {
      if (current) setLocated({ focus, message });
    }).catch(() => {
      if (current) {
        setLocated(undefined);
        reportSource();
      }
    });
    return () => { current = false; };
  }, [chat.id, focus, revision]);

  useLayoutEffect(() => {
    if (!ready || !visible || !sourceMessage || appliedFocus.current === focus || !sourceRow.current) return;
    appliedFocus.current = focus;
    nearBottom.current = false;
    sourceRow.current.scrollIntoView({ block: "center" });
    sourceRow.current.focus({ preventScroll: true });
  }, [focus, sourceMessage, visible, ready]);

  const deleteAi = (id: string, kind: "prompt" | "reply" | "job") =>
    void ai.deleteLocal(chat.id, id, kind).catch(error => setRecallError(errorMessage(error)));
  const [receipt, setReceipt] = useState<MessageReceipt | null>(null);
  const viewedBody = useRef<HTMLDivElement>(null);
  const openMenu = useMenu();
  const { save, saving, failure: saveFailure } = useAttachmentActions(changed);
  const [shownUploads, setShownUploads] = useState<ReadonlySet<string>>(new Set());
  const press = useRef<{ anchor: HTMLElement; x: number; y: number; timer: number; opened: boolean; released?: number }>(undefined);
  const lastSeq = page?.items[0]?.seq;
  const chatUploads = transfers.filter(job => job.direction === "upload" && job.conversation_id === chat.id);
  const pending = chatUploads.filter(job => job.status !== "complete");
  const published = new Set(page?.items.map(message => message.attachment?.id));
  const sharedAiReplies = new Set(page?.items.filter(message => message.ai_provider && !message.recalled
    && !message.expired && message.sender.id === own.id).map(message => message.nonce));
  useEffect(() => {
    if (!fullClient) return;
    setShownUploads(previous => {
      const seen = new Set(transfers.filter(job => job.direction === "upload" && job.conversation_id === chat.id
        && !page?.items.some(message => message.attachment?.id === job.attachment.id)
        && (job.status !== "complete" || previous.has(job.attachment.id))).map(job => job.attachment.id));
      return seen.size === previous.size && [...seen].every(id => previous.has(id)) ? previous : seen;
    });
  }, [chat.id, page?.items, transfers]);
  const uploads = fullClient ? chatUploads.filter(job => !published.has(job.attachment.id)
    && (job.status !== "complete" || shownUploads.has(job.attachment.id))).map(job => {
    const time = job.created_at ?? chat.activity_at;
    const message: Message = { seq: 0, conversation_id: chat.id, sender: own, created_at: time,
      text: null, attachment: job.attachment, recalled: false };
    return {
      transfer: job, reply: undefined, aiPrompt: undefined, aiJob: undefined,
      time, rank: 0, promptId: "", key: "file/" + job.attachment.id, message,
    };
  }) : [];
  const downloads = new Map(transfers.filter(job => job.direction === "download").map(job => [job.attachment.id, job]));
  const promptTimeById = new Map(aiChat.prompts.map(item => [item.id, item.created_at]));
  const ordinaryMessages = page?.items ?? [];
  const messages = sourceMessage && !ordinaryMessages.some(message => message.seq === sourceMessage.seq)
    ? [...ordinaryMessages, sourceMessage] : ordinaryMessages;
  const assistantByProvider = new Map(aiChat.assistants.map(item => [item.provider, item.name]));
  const history = !ready ? [] : [
    ...messages.map(message => ({
      message, reply: undefined, transfer: undefined, aiPrompt: undefined, aiJob: undefined,
      time: message.created_at, rank: 0, promptId: "",
      key: fullClient && message.attachment ? "file/" + message.attachment.id
        : fullClient && message.nonce ? "send/" + message.sender.id + "/" + message.nonce : String(message.seq),
    })),
    ...uploads,
    ...aiChat.prompts.map(aiPrompt => ({
      message: undefined, reply: undefined, transfer: undefined, aiPrompt, aiJob: undefined,
      time: aiPrompt.created_at, rank: 1, promptId: aiPrompt.id, key: "ai-prompt/" + aiPrompt.id,
    })),
    ...aiChat.jobs.map(aiJob => ({
      message: undefined, reply: undefined, transfer: undefined, aiPrompt: undefined, aiJob,
      time: promptTimeById.get(aiJob.prompt_id) ?? aiJob.created_at, rank: 2, promptId: aiJob.prompt_id,
      key: "ai-job/" + aiJob.id,
    })),
    ...aiChat.replies.filter(reply => fullClient || !sharedAiReplies.has(reply.id)).map(reply => ({
      message: undefined, reply, transfer: undefined, aiPrompt: undefined, aiJob: undefined,
      time: fullClient ? reply.created_at : promptTimeById.get(reply.prompt_id) ?? reply.created_at, rank: 2, promptId: reply.id,
      key: reply.id,
    })),
  ].sort((a, b) =>
    a.time - b.time
    || (a.promptId < b.promptId ? -1 : a.promptId > b.promptId ? 1 : 0)
    || a.rank - b.rank
    || (a.message?.seq ?? Infinity) - (b.message?.seq ?? Infinity),
  );
  const bySequence = new Map(messages.map(message => [message.seq, message]));
  let lastMessage: Message | undefined;
  for (let i = history.length - 1; i >= 0; i--) {
    if (history[i].message) {
      lastMessage = history[i].message;
      break;
    }
  }
  const receiptMessage = readReceipts && !chat.title && lastMessage
    && lastMessage.seq > 0 && lastMessage.seq === chat.preview_seq && !lastMessage.recalled
    && !lastMessage.expired && !lastMessage.ai_provider ? lastMessage : undefined;
  const sent = receiptMessage?.sender.id === own.id ? receiptMessage.seq : undefined;
  const incomingReceipt = receiptMessage?.sender.id !== own.id ? receiptMessage?.seq : undefined;
  const [onScreen, setOnScreen] = useState<number>();
  const viewed = onScreen === incomingReceipt ? incomingReceipt : undefined;
  useLayoutEffect(() => {
    const content = viewedBody.current?.querySelector(".message-content");
    if (!incomingReceipt || !content || !viewport.current) return;
    const observer = new IntersectionObserver(([item]) => {
      setOnScreen(item.intersectionRect.height > 0 && item.intersectionRect.width > 0 ? incomingReceipt : undefined);
    }, { root: viewport.current });
    observer.observe(content);
    return () => { observer.disconnect(); setOnScreen(undefined); };
  }, [incomingReceipt]);
  const receiptState = receipt?.seq === sent ? receipt?.status : undefined;
  const observed = Math.min(loadedHead, chat.latest_seq);
  const readThrough = ready && visible && !away && observed > chat.read_through ? observed : undefined;
  let previousTime: number | undefined;

  useEffect(() => () => window.clearTimeout(press.current?.timer), []);

  useEffect(() => {
    if (!sent) setReceipt(null);
    if (!readThrough && !sent && !viewed) return;
    let disposed = false;
    let timer: number | undefined;
    let marking = readThrough;
    async function update() {
      try {
        const element = viewport.current;
        const active = visible && element?.getClientRects().length && document.visibilityState === "visible" && document.hasFocus()
          && !document.querySelector("dialog[open]");
        const through = active ? marking : undefined;
        let shown: number | undefined;
        if (active && viewed && element) {
          const view = element.getBoundingClientRect();
          const content = viewedBody.current?.querySelector(".message-content :is(.bubble, .chat-media, .chat-file-card)")?.getBoundingClientRect();
          if (content && Math.min(content.bottom, view.bottom, window.innerHeight) > Math.max(content.top, view.top, 0)) {
            shown = viewed;
          }
        }
        if (!through && !sent && !shown) return;
        const result = await api.readUpdate(chat.id, through, sent, shown);
        if (disposed) return;
        setReceipt(result);
        if (through) {
          marking = undefined;
          void refresh();
        }
      } catch { if (!disposed) setReceipt(null); }
      finally {
        if (!disposed && (marking || viewed || sent)) timer = window.setTimeout(update, 1700);
      }
    }
    void update();
    return () => { disposed = true; window.clearTimeout(timer); };
  }, [chat.id, readThrough, sent, viewed, refresh, visible]);

  useLayoutEffect(() => {
    const view = viewport.current;
    if (visible && nearBottom.current && view?.getClientRects().length) view.scrollTop = view.scrollHeight;
  }, [visible, ready, lastSeq, pending.length, aiChat.prompts.length, aiChat.jobs.length, aiChat.replies.length]);

  useEffect(() => {
    const view = viewport.current;
    if (!view) return;
    const resize = new ResizeObserver(() => {
      if (nearBottom.current && view.getClientRects().length) view.scrollTop = view.scrollHeight;
    });
    resize.observe(view);
    const log = view.querySelector(".messages");
    if (log) resize.observe(log);
    return () => resize.disconnect();
  }, []);

  async function recall(seq: number) {
    if (recalling !== undefined) return;
    setRecalling(seq);
    setRecallError("");
    try { await api.recall(chat.id, seq); await refresh(); }
    catch (error) { setRecallError(errorMessage(error)); }
    finally { setRecalling(undefined); }
  }

  async function deleteForMe(seq: number) {
    setRecallError("");
    try { await hide(seq); } catch (error) { setRecallError(errorMessage(error)); }
  }

  async function retry(nonce: string) {
    setRecallError("");
    try { await api.retryMessage(nonce); } catch (error) { setRecallError(errorMessage(error)); }
    finally { void refresh(); }
  }

  function checkScroll() {
    const element = viewport.current;
    if (!visible || !element?.getClientRects().length) return;
    nearBottom.current = element.scrollHeight - element.scrollTop - element.clientHeight < 100;
    setAway(!nearBottom.current);
  }

  function openedByPress(anchor: HTMLElement) {
    const active = press.current;
    return active?.anchor === anchor && active.opened
      && (active.released === undefined || Date.now() - active.released < 500);
  }

  return <>
    {aiChat.retryHistory && <AiHistoryNotice retry={aiChat.retryHistory} />}
    <div className="timeline-wrap">
    <div className="timeline" ref={viewport} onScroll={checkScroll} onPointerDown={clearMessageSelectionOnBlank}>
      {failure && <p className="inline-error" role="alert">{failure}</p>}
      {recallError && <p className="inline-error" role="alert">{recallError}</p>}
      {saveFailure && <p className="inline-error" role="alert">{saveFailure}</p>}
      {!ready && !failure && <div className="history-placeholder">
        <PreviewWait label={t("Loading messages", "正在加载消息")} />
      </div>}
      {ready && page?.has_more && <button className="button subtle more" disabled={loading} onClick={() => void older()}>{t("Older messages", "更早的消息")}</button>}
      {ready && !aiChat.retryHistory && page && history.length === 0 && pending.length === 0 && <Blank icon={<MessageCircle size={27} />} title={t("No messages yet", "暂无消息")} />}
      <div className="messages" role="log" aria-busy={!ready} aria-label={t("Messages", "消息")}>
        {history.map(({ message, reply, transfer, aiPrompt, aiJob, key, time }) => {
          const newGroup = startsTimeGroup(time, previousTime);
          previousTime = time;
          if (aiPrompt) {
            return <Fragment key={key}>
              {newGroup && <div className="day-divider"><ChatTime value={time} /></div>}
              <AiPromptBubble prompt={aiPrompt} assistantName={assistantByProvider.get(aiPrompt.provider)} sender={own}
                menu={fullClient ? privateMenu(aiPrompt.prompt_text, () => deleteAi(aiPrompt.id, "prompt")) : undefined} />
            </Fragment>;
          }
          if (aiJob) {
            return <Fragment key={key}>
              {newGroup && <div className="day-divider"><ChatTime value={time} /></div>}
              <AiJobBubble job={aiJob} onCancel={aiChat.cancelJob} onDismiss={aiChat.dismissJob}
                menu={fullClient ? privateMenu(undefined, () => deleteAi(aiJob.id, "job")) : undefined} />
            </Fragment>;
          }
          const provider = message?.ai_provider ?? reply?.provider;
          const mine = message?.sender.id === own.id;
          // Local outbox entries keep their React key when the server replaces their temporary sequence.
          const arrived = !!message && newestAtOpen !== undefined && message.seq > newestAtOpen;
          const animated = reply ? reply.created_at >= openedAt
            : mine && fullClient ? time >= openedAt && (arrived || !!message?.pending || !!transfer) : arrived;
          const now = Date.now() + clockOffset;
          const canRecall = !!message && message.seq > 0 && mine && (fullClient || !provider) && !message.recalled && !message.expired && now - (message.published_at ?? time) <= 5 * 60_000;
          const avatar = provider ? <ProviderLogo provider={provider} /> : <button className="person-link message-avatar"
            aria-label={t(`View ${displayName(message!.sender, remarks)}'s profile`, `查看 ${displayName(message!.sender, remarks)} 的资料`)} onClick={() => open?.(message!.sender)}>
            <PersonAvatar user={message!.sender} />
          </button>;
          const text = message?.text ?? reply?.text;
          const sources = !message?.recalled && !message?.expired ? reply?.sources ?? message?.ai_sources : undefined;
          const file = message?.attachment;
          const download = file ? downloads.get(file.id) : undefined;
          const expiredFile = !!message && (fileExpired(message, now) || (!message.local_file && download?.status === "expired"));
          const mobileShare = message?.local_file || download?.status === "complete";
          const exportBusy = download?.saving_as && (download.status === "running" || download.status === "queued");
          const offerFileAction = file && (mobile
            ? (mobileShare || canPreview(file)) && (!download || download.status === "complete")
            : !exportBusy);
          const deliveryEnded = message === lastMessage && mine && !message?.recalled && !message?.pending && !file
            && message?.expires_at !== undefined && message.expires_at <= now && !receiptState;
          const receiptStatus = message && message.seq === sent ? receiptState : undefined;
          const inlineFailure = !fullClient && message?.pending && (message.pending.blocked || message.pending.error)
            ? message.pending : undefined;
          async function changeTransfer(action: "resume" | "discard") {
            if (!transfer) return;
            try { await api.transferAction(action, transfer); changed(); }
            catch (error) { setRecallError(errorMessage(error)); }
          }
          function actions(selection?: string, fileCard = false) {
            // The card owns file operations. The surrounding message row
            // keeps quote, recall and delete, and transfers keep recovery.
            if (fileCard && desktop && file && !transfer && message && message.seq > 0 && !expiredFile) {
              return [saveFileItem(() => void save(file.id), saving || !!exportBusy)];
            }
            const copy = message?.recalled || message?.expired ? undefined : selection || text;
            return [
              ...(transfer ? [
                ...(transfer.status === "failed" || transfer.status === "paused" ? [{
                  label: transfer.status === "failed" ? actionLabels.retry : t("Resume", "继续"),
                  icon: transfer.status === "failed" ? <RotateCcw size={15} /> : <Upload size={15} />,
                  action: () => void changeTransfer("resume"),
                }] : []),
                ...(transfer.status !== "complete" ? [{
                  label: t("Cancel upload", "取消上传"),
                  icon: <X size={15} />,
                  danger: true,
                  action: () => void changeTransfer("discard"),
                }, {
                  label: t("Delete here and keep uploading", "仅删本机记录，继续上传"),
                  icon: <Trash2 size={15} />,
                  divider: true,
                  danger: true,
                  action: () => void api.hidePendingUpload(chat.id, transfer.attachment.id)
                    .then(() => { changed(); void refresh(); })
                    .catch(error => setRecallError(errorMessage(error))),
                }] : []),
              ] : []),
              ...(file && offerFileAction && !transfer && !expiredFile && (mobile || (mediaKind(file) && canPreview(file))) ? [mobile
                ? { label: mobileShare ? t("Share", "分享") : t("Download", "下载"),
                  icon: mobileShare ? <Share size={15} /> : <Download size={15} />,
                  disabled: saving, action: () => void save(file.id) }
                : saveFileItem(() => void save(file.id), saving)] : []),
              ...(copy ? [{ label: selection ? t("Copy selection", "复制所选文字") : t("Copy", "复制"), icon: <Copy size={15} />, action: () => {
                void copyText(copy).catch(error => setRecallError(errorMessage(error)));
              } }] : []),
              ...(message && message.seq > 0 && !message.recalled && !message.expired && !expiredFile ? [{ label: selection ? t("Quote message", "引用整条消息") : t("Quote", "引用"), icon: <Reply size={15} />, action: () => {
                setDraft(previous => ({ ...previous, quote: message, nonce: undefined }));
                viewport.current?.closest(".chat-view")?.querySelector<HTMLTextAreaElement>(".composer textarea")?.focus();
              } }] : []),
              ...(canRecall ? [{ label: t("Recall message", "撤回消息"), icon: <Undo2 size={15} />, disabled: recalling !== undefined,
                action: () => void recall(message.seq) }] : []),
              ...(message && !transfer && message.seq !== 0 ? [{ label: t("Delete on this device", "仅从本机删除"), danger: true, icon: <Trash2 size={15} />, action: () => void deleteForMe(message.seq) }] : []),
            ];
          }
          return <Fragment key={key}>
            {newGroup && <div className="day-divider"><ChatTime value={time} /></div>}
            <div className={"message-row" + (mine ? " mine" : "") + (animated ? " message-arrival" : "")}
              tabIndex={0} aria-haspopup="menu"
              data-seq={message?.seq}
              data-menu-state={[message?.seq, message?.recalled, message?.expired, canRecall, transfer?.status,
                file && [expiredFile, offerFileAction, mobileShare, saving].join("/")].join(":")}
              ref={sourceMessage && sourceMessage.seq === message?.seq ? sourceRow : undefined}
              onContextMenu={event => {
                window.clearTimeout(press.current?.timer);
                const selection = selectedText(event.currentTarget);
                event.preventDefault();
                const card = event.target instanceof Element && !!event.target.closest(".chat-file-card");
                if (!openedByPress(event.currentTarget)) openMenu(event.currentTarget, actions(selection, card),
                  event.clientX || event.clientY ? { x: event.clientX, y: event.clientY } : undefined);
              }}
              onPointerDown={event => {
                window.clearTimeout(press.current?.timer);
                press.current = undefined;
                if (event.pointerType === "mouse" || !event.isPrimary
                  || !(event.target instanceof Element && !event.target.closest(".rich-code-actions button") && event.target.closest(
                    ".bubble, .media-tile, .file-main"
                  ))) return;
                const anchor = event.currentTarget;
                const isCurrent = captureMenuTarget(anchor);
                const point = { x: event.clientX, y: event.clientY };
                const timer = window.setTimeout(() => {
                  if (!press.current || !isCurrent()) return;
                  press.current.opened = true;
                  openMenu(anchor, actions(undefined, !!anchor.querySelector(".chat-file-card")), point);
                }, 550);
                press.current = { ...point, anchor, timer, opened: false };
              }}
              onPointerMove={event => {
                const active = press.current;
                if (active && Math.hypot(event.clientX - active.x, event.clientY - active.y) > 10) window.clearTimeout(active.timer);
              }}
              onPointerUp={() => {
                if (press.current) {
                  window.clearTimeout(press.current.timer);
                  press.current.released = Date.now();
                }
              }}
              onPointerLeave={() => window.clearTimeout(press.current?.timer)}
              onPointerCancel={() => {
                window.clearTimeout(press.current?.timer);
                press.current = undefined;
              }}
              onClickCapture={event => {
                if (openedByPress(event.currentTarget) && event.detail > 0) {
                  event.preventDefault();
                  event.stopPropagation();
                  press.current = undefined;
                }
              }} {...(fullClient && reply ? privateMenu(text ?? undefined, () => deleteAi(reply.id, "reply")) : {})}>
              {!mine && avatar}
              <div className={"message-body" + (file ? " attachment-body" : "")}
                ref={incomingReceipt !== undefined && message?.seq === incomingReceipt ? viewedBody : undefined}>
                {chat.title && !provider && !mine && <span className="message-author">{displayName(message!.sender, remarks)}</span>}
                {message?.reply_to !== undefined && !message.recalled && <QuotedMessage conversation={chat.id} seq={message.reply_to}
                  known={bySequence.get(message.reply_to)} hidden={hidden.has(message.reply_to) || recalled.has(message.reply_to)} />}
                <div className="message-content">
                  {mine && <MessageDelivery pending={inlineFailure ? undefined : message?.pending} upload={transfer}
                    retry={!inlineFailure && message?.pending?.blocked && message.nonce ? () => void retry(message.nonce!)
                      : transfer && (transfer.status === "failed" || transfer.status === "paused")
                        ? () => void changeTransfer("resume") : undefined}
                    receipt={receiptStatus} ended={fullClient && deliveryEnded} />}
                  {message?.recalled ? <div className="bubble recalled-message">{t("Message recalled", "消息已撤回")}</div>
                  : message && file ? <ChatAttachment key={file.id} message={message} transfer={download} upload={transfer}
                    expired={expiredFile} onChanged={changed} open={() => openMedia(message)} />
                    : message?.expired ? <div className="bubble recalled-message">
                      {message.expired === "file" ? t("File expired. Ask the sender to resend it.", "文件已过期，请联系发送者重发。") : t("Message expired before delivery.", "消息送达前已过期。")}
                    </div>
                    : <RichMessage text={text} cacheKey={message ?? reply} />}
                </div>
                {sources && <AiSources hidden={hidden} recalled={recalled} sources={sources} failed={error => setRecallError(errorMessage(error))} open={number => {
                  void (reply ? ai.source(reply.id, number) : ai.sharedSource(chat.id, message!.seq, number))
                    .then(original => { if (original) setLocalSource({ seq: original.seq }); }).catch(reportSource);
                }} />}
                <div className={reply ? "message-meta ai-reply-meta" : "message-meta"}>
                  {transfer && transfer.status !== "complete" &&
                    <UploadFeedback transfer={transfer} change={changeTransfer} />}
                  {inlineFailure && <>
                    <small role="alert">{inlineFailure.error ? errorMessage(inlineFailure.error) : t("Could not send", "发送失败")}</small>
                    {inlineFailure.blocked && message?.nonce && <button className="text-button" type="button"
                      onClick={() => void retry(message.nonce!)}><RotateCcw size={13} />{t("Retry", "重试")}</button>}
                  </>}
                  {!fullClient && deliveryEnded
                    && <small>{t("Delivery period ended without confirmation.", "发送期限已过，未确认送达。")}</small>}
                  {reply && <>
                    <small className="ai-only-you-badge"><LockKeyhole size={12} aria-hidden="true" />{t("Only visible to you", "仅自己可见")}</small>
                    {!managed(reply.provider) && <button type="button" className="icon-button" title={shareLabel} aria-label={shareLabel} aria-haspopup="dialog"
                      onClick={() => setSharingReply(reply)}><Share size={17} aria-hidden="true" /></button>}
                    {!fullClient && <button type="button" className="icon-button ai-reply-remove" aria-label={removeLabel} title={removeLabel}
                      aria-haspopup="dialog" onClick={() => setRemoveReply(reply.id)}><Trash2 size={16} aria-hidden="true" /></button>}
                  </>}

                </div>
              </div>
              {mine && avatar}
            </div>
          </Fragment>;
        })}
      </div>
    </div>
    {visible && ready && page && !sourceFocus && <UnreadJump viewport={viewport} chat={chat} own={own.id} page={page} latestAiSeq={latestAiSeq}
      hidden={hidden} recalled={recalled} loading={loading} expandOlder={expandOlder} onJump={row => {
        const view = viewport.current;
        if (!view) return;
        view.scrollTop += row.getBoundingClientRect().top - view.getBoundingClientRect().top - Math.min(64, view.clientHeight * .15);
        checkScroll();
        row.focus({ preventScroll: true });
        if (window.matchMedia("(prefers-reduced-motion: no-preference)").matches) {
          row.querySelector(".message-content")?.animate([
            { outline: "3px solid rgb(8 124 240 / .45)", outlineOffset: "2px" },
            { outline: "3px solid transparent", outlineOffset: "7px" },
          ], { duration: 900, easing: "ease-out" });
        }
      }} />}
    {away && <LatestJump viewport={viewport} onReachEnd={checkScroll} />}
  </div>
    {!fullClient && pending.length > 0 && <section className="composer-transfers" aria-label={t("Pending uploads", "待上传文件")}>
      <TransferList transfers={pending} onChanged={changed} inChat />
    </section>}
    <Composer conversation={chat.id} refresh={refresh} pickAttachments={pickAttachments} pasteFiles={pasteFiles} changed={changed} aiChat={aiChat}
      page={page} loading={loading} older={older} draft={draft} setDraft={setDraft}
      sending={sending} beginSending={beginSending} endSending={endSending}
      quoteUnavailable={!!draft.quote && (recalled.has(draft.quote.seq) || hidden.has(draft.quote.seq))} />
    {removeReply && <Dialog title={t("Delete this AI reply?", "删除这条 AI 回复？")} close={() => setRemoveReply(undefined)}>
      <p>{t("Only this device is affected. Shared copies stay in the chat.", "仅从本机删除，已分享的内容仍保留在聊天中。")}</p>
      <div className="dialog-actions">
        <button className="button subtle" onClick={() => setRemoveReply(undefined)}>{t("Cancel", "取消")}</button>
        <button className="button danger" onClick={() => {
          aiChat.dismiss(removeReply);
          setRemoveReply(undefined);
        }}>{t("Delete", "删除")}</button>
      </div>
    </Dialog>}
    {sharingReply && <ShareAiReply key={sharingReply.id} reply={sharingReply}
      members={chat.members.filter(user => user.id !== own.id)} close={() => setSharingReply(undefined)} published={async () => {
        await refresh();
        setSharingReply(undefined);
      }} />}
  </>;
}

function receiptLabel(status: MessageReceipt["status"]) {
  return status === "read" ? t("Read", "已读") : t("Delivered", "已送达");
}

function UploadFeedback({ transfer, change }: {
  transfer: Transfer; change: (action: "discard" | "resume") => Promise<void>;
}) {
  const [changing, setChanging] = useState(false);
  const visible = useDelayedStatus(true);
  const { error, status, received, attachment } = transfer;
  const retry = status === "failed" || status === "paused";
  if (!visible && !retry && !error && status !== "expired") return null;
  const info = status === "expired" ? t("Upload expired. Add the file again.", "上传已过期，请重新添加文件。")
    : status === "queued" ? (error ? t("Queued for retry", "等待重试") : t("Queued", "排队中"))
      : status === "paused" ? t("Paused", "已暂停")
        : status === "failed" ? t("Upload failed", "上传失败")
          : received === attachment.size ? t("Verifying upload…", "正在校验文件…")
            : t("Uploading", "上传中") + " · " + transferPercent(transfer) + "%";
  async function action(type: "discard" | "resume") {
    setChanging(true);
    try { await change(type); } finally { setChanging(false); }
  }
  return <div className="upload-feedback">
    <small role="status" className={status === "failed" || status === "expired" ? "danger" : undefined}>
      {info}{error && " · " + errorMessage(error)}
    </small>
    {retry && <button className="text-button" type="button" disabled={changing} onClick={() => void action("resume")}>
      {status === "paused" ? t("Resume", "继续") : actionLabels.retry}
    </button>}
    <button className="text-button" type="button" disabled={changing} onClick={() => void action("discard")}>
      {t("Cancel upload", "取消上传")}
    </button>
  </div>;
}

function MessageDelivery({ pending, upload, receipt, ended, retry }: {
  pending?: Message["pending"]; upload?: Transfer; receipt?: MessageReceipt["status"]; ended?: boolean; retry?: () => void;
}) {
  const error = pending?.error || (upload?.status === "queued" ? undefined : upload?.error);
  const busy = !!pending && !pending.blocked && !error || upload?.status === "queued"
    || upload?.status === "running" || upload?.status === "complete";
  const failed = !!error || pending?.blocked || upload?.status === "failed" || upload?.status === "expired";
  const showPending = useDelayedStatus(busy && !failed && !retry);
  if (busy && !failed && !retry && !showPending) return <div className="message-delivery" aria-hidden />;
  const percentage = upload?.status === "running" && upload.attachment.size > 0
    ? Math.min(100, Math.max(0, transferPercent(upload))) : undefined;
  const status = failed ? (error ? errorMessage(error) : t("Could not send", "发送失败"))
    : upload?.status === "paused" ? t("Waiting to upload", "待上传")
      : upload?.status === "complete" ? t("Updating chat", "正在更新聊天")
      : upload?.status === "running" ? t("Uploading", "上传中") + (percentage == null ? "" : ` · ${percentage}%`)
        : upload?.status === "queued" ? t("Queued", "排队中")
          : busy ? t("Queued", "排队中") : ended ? t("Delivery period ended without confirmation.", "发送期限已过，未确认送达。") : receipt && receiptLabel(receipt);
  const retryLabel = upload?.status === "paused" ? t("Resume", "继续") : actionLabels.retry;
  return <div className="message-delivery">
    <span className="sr-only" role="status">{status}</span>
    {retry ? <button type="button" className={"message-delivery-action" + (failed ? " danger" : "")}
      title={retryLabel + " · " + status} aria-label={retryLabel + ": " + status} onClick={retry}>
      {failed ? <CircleAlert size={16} aria-hidden /> : <Upload size={16} aria-hidden />}
    </button> : status && <span className={failed ? "danger" : receipt ? "read-mark" : undefined}
      title={status} tabIndex={failed || ended ? 0 : undefined} aria-label={status} role="img">
      {failed || ended ? <CircleAlert size={16} aria-hidden />
        : upload?.status === "queued" ? <Clock size={15} aria-hidden />
          : percentage != null ? <svg className="message-delivery-progress" aria-hidden width="18" height="18" viewBox="0 0 18 18" fill="none" stroke="currentColor" strokeWidth="2">
            <circle cx="9" cy="9" r="7" opacity=".22" />
            <circle cx="9" cy="9" r="7" strokeLinecap="round" pathLength="100" strokeDasharray="100" strokeDashoffset={100 - percentage} />
          </svg>
          : busy ? <span className="message-delivery-ring preview-spinner" aria-hidden />
            : receipt === "read" ? <CheckCheck size={16} aria-hidden /> : <Check size={16} aria-hidden />}
    </span>}
  </div>;
}

function QuotedMessage({ conversation, seq, known, hidden }: { conversation: string; seq: number; known?: Message; hidden: boolean }) {
  const [loaded, setLoaded] = useState<Message | null>(null);
  const { remarks } = useContext(People);
  useEffect(() => {
    if (known || hidden) return;
    let current = true;
    void api.quotedMessage(conversation, seq).then(value => { if (current) setLoaded(value); }).catch(() => {});
    return () => { current = false; };
  }, [conversation, seq, known, hidden]);
  const quote = known ?? loaded;
  return <div className="message-quote"><Reply size={14} />{quote && !hidden && !quote.recalled && !quote.expired
    ? <span><strong>{displayName(quote.sender, remarks)}</strong> {quote.text === null ? quote.attachment?.name : messageSummary(quote.text, quote)}</span>
    : <span>{t("Message unavailable", "消息不可用")}</span>}</div>;
}

function Composer({ conversation, refresh, pickAttachments, pasteFiles, changed, aiChat, page, loading, older, draft: saved, setDraft, sending, beginSending, endSending, quoteUnavailable }: {
  conversation: string; refresh: () => Promise<void>; pickAttachments: (kind: "file" | "folder") => Promise<void>; pasteFiles: () => Promise<boolean>; changed: () => void;
  aiChat: ChatAssistants; page?: Page; loading: boolean; older: () => Promise<void>; quoteUnavailable: boolean;
} & ChatDraft) {
  const { remarks } = useContext(People);
  const openTools = useMenu();
  const openEditMenu = useEditMenu();
  const toolsAnchor = useMenuAnchor();
  const draft = saved.text;
  const quote = quoteUnavailable ? undefined : saved.quote;
  const attachments = saved.attachments ?? [];
  const [previewId, setPreviewId] = useState<string>();
  const [view, setView] = useState<string>();
  const [menu, setMenu] = useState(false);
  const [menuIndex, setMenuIndex] = useState(0);
  const [request, setRequest] = useState<{ id: string; assistant: Assistant; prompt: string; text: string }>();
  const requireAiNotice = useAiTerms();
  const textarea = useRef<HTMLTextAreaElement>(null);
  const clipboardFileCheck = useClipboardFileCheck();
  const menuId = useId();
  const mention = assistantMention(draft);
  const prefix = mention?.prefix ?? "";
  const prompt = mention?.prompt ?? draft.trim();
  const waitingForAssistants = !quote && !!mention && (aiChat.loadingAssistants || !!aiChat.retryAssistants);
  const matches = aiChat.assistants.filter(entry => entry.name.toLowerCase() === prefix);
  const assistant = !quote && matches.length === 1 ? matches[0] : undefined;
  const ambiguous = !quote && matches.length > 1;
  const suggestions = aiChat.assistants.filter(entry => entry.name.toLowerCase().startsWith(prefix));
  const activeOption = suggestions[menuIndex];

  useLayoutEffect(() => {
    const id = crypto.randomUUID();
    let current = true;
    void ai.openView(id, conversation).then(() => { if (current) setView(id); })
      .catch(error => { if (current) setFailure(errorMessage(error)); });
    return () => {
      current = false;
      void ai.closeView(id).catch(() => {});
    };
  }, [conversation]);

  function choose(entry: Assistant) {
    setDraft(previous => ({ ...previous, text: "@" + entry.name + " " + prompt, nonce: undefined, quote: undefined }));
    setMenu(false);
    textarea.current?.focus();
  }

  useEffect(() => {
    if (!request) return;
    const stop = listen("zibblu-ai-access-changed", () => setRequest(undefined));
    return () => { void stop.then(unlisten => unlisten()); };
  }, [request]);

  function closeRequest() {
    if (view && request) void ai.cancel(view, request.id).catch(() => {});
    setRequest(undefined);
  }
  const [preparing, setPreparing] = useState(false);
  const [checkingPaste, setCheckingPaste] = useState(false);
  const [failure, setFailure] = useState("");
  // The ordinary chat outbox must never adopt a file meant for an AI question.
  const privateIntent = !!assistant || waitingForAssistants || ambiguous || menu;
  const privateFileHint = t(
    "Enter your question, then use + to attach files for AI only.",
    "输入问题后，点 + 选择仅用于本次 AI 提问的文件。",
  );
  useLayoutEffect(() => {
    if (!privateIntent || request) return;
    const reject = (event: Event) => {
      if (event.defaultPrevented) return;
      event.preventDefault();
      void api.cancelAttachmentOffer((event as CustomEvent<string>).detail).catch(() => {});
      setFailure(privateFileHint);
    };
    window.addEventListener("zibblu-ai-drop", reject);
    return () => window.removeEventListener("zibblu-ai-drop", reject);
  }, [privateIntent, privateFileHint, request]);
  const maxTextKiB = assistant ? 8 : 64;
  const oversized = new TextEncoder().encode(draft.trim()).length > maxTextKiB * 1024;
  const previewItem = previewId ? attachments.find(item => item.id === previewId) : undefined;
  const sendLabel = assistant ? t("Ask AI", "向 AI 提问")
    : sending ? t("Sending message", "正在发送消息") : t("Send message", "发送消息");
  const attachLabel = mobile ? t("Attach a file", "添加附件") : t("Attach a file or folder", "添加文件或文件夹");

  function removeAttachment(id: string) {
    if (sending) return;
    setDraft(previous => ({
      ...previous,
      attachments: previous.attachments?.filter(item => item.id !== id),
    }));
    if (previewId === id) setPreviewId(undefined);
    void api.removeDraftAttachment(id).catch(() => {});
  }

  async function chooseInputs() {
    if (!assistant || !prompt || !view || request || oversized || attachments.length || !beginSending()) return;
    const id = crypto.randomUUID();
    setMenu(false);
    setFailure("");
    try {
      await requireAiNotice();
      await ai.begin(view, id);
      setRequest({ id, assistant, prompt, text: draft.trim() });
    } catch (error) { setFailure(errorMessage(error)); }
    finally { endSending(); }
  }

  async function sendAgent(config: Assistant) {
    if (!view || !prompt || !beginSending()) return;
    const text = draft.trim();
    setMenu(false);
    setFailure("");
    try {
      await requireAiNotice();
      await ai.startAgent(view, config, prompt);
      setDraft(previous => previous.text.trim() === text ? { ...previous, text: "", nonce: undefined } : previous);
    } catch (error) {
      setFailure(errorMessage(error));
    } finally {
      endSending();
    }
  }

  async function send(event: FormEvent) {
    event.preventDefault();
    const text = draft.trim();
    const pendingAttachments = attachments;
    if (oversized || sending || checkingPaste || request || waitingForAssistants || ambiguous || quoteUnavailable || (!text && pendingAttachments.length === 0)) return;
    if (desktop) textarea.current?.focus({ preventScroll: true });
    if (assistant) {
      if (pendingAttachments.length > 0) {
        setFailure(t("Send or remove the attachments before asking AI.", "请先发送或移除附件，再向 AI 提问。"));
        return;
      }
      await sendAgent(assistant);
      return;
    }
    if (!beginSending()) return;
    setFailure("");
    const target = conversation;
    let textFailed = false;
    let anyAttachmentQueued = false;
    try {
      if (text) {
        const nonce = saved.nonce ?? crypto.randomUUID();
        setDraft(previous => ({ ...previous, nonce }));
        try {
          await api.send(target, text, nonce, quote?.seq);
          setDraft(previous => previous.nonce === nonce
            ? { ...previous, text: "", quote: undefined, nonce: undefined } : previous);
          void refresh();
        } catch (error) {
          textFailed = true;
          setFailure(errorMessage(error));
        }
      }
      if (!textFailed && pendingAttachments.length > 0) {
        for (const item of pendingAttachments) {
          try {
            await api.enqueueDraftAttachment(target, item.id);
            anyAttachmentQueued = true;
            setDraft(previous => ({
              ...previous,
              attachments: previous.attachments?.filter(entry => entry.id !== item.id),
            }));
          } catch (error) {
            const reason = isSourceChanged(error)
              ? t("File changed. Remove it and add it again.", "文件已更改，请移除后重新添加。")
              : errorMessage(error);
            setDraft(previous => ({
              ...previous,
              attachments: previous.attachments?.map(entry => entry.id === item.id ? { ...entry, error: reason } : entry),
            }));
          }
        }
        if (anyAttachmentQueued) {
          changed();
          void refresh();
        }
      }
    } finally {
      endSending();
    }
  }

  async function pick(kind: "file" | "folder") {
    if (preparing || sending) return;
    setPreparing(true);
    try { await pickAttachments(kind); }
    finally { setPreparing(false); }
  }

  async function preparePastedFiles(files: File[]) {
    setFailure("");
    setCheckingPaste(true);
    try {
      for (const file of files) {
        if (file.size > MAX_IMAGE_BYTES) {
          setFailure(t("For files over 16 MiB, use Add file.", "超过 16 MiB 的文件请使用“添加文件”。"));
          return;
        }
        const image = /^image\/(png|jpeg|gif|webp|bmp)$/i.test(file.type);
        const added = await api.addPastedDraft(conversation, await file.arrayBuffer(), image ? undefined : file.name);
        setDraft(previous => ({ ...previous, attachments: [...(previous.attachments ?? []), added] }));
      }
    } catch (error) { setFailure(errorMessage(error)); }
    finally { setCheckingPaste(false); }
  }

  async function checkClipboardFiles() {
    try { return await pasteFiles(); }
    catch (error) {
      setFailure(errorMessage(error));
      return true;
    }
  }

  async function pasteClipboardAttachment() {
    if (privateIntent) { setFailure(privateFileHint); return; }
    if (sending || checkingPaste || await checkClipboardFiles()) return;
    setFailure("");
    setCheckingPaste(true);
    try {
      const bytes = await api.readClipboardImage();
      if (!bytes.byteLength) {
        setFailure(t("Nothing to paste.", "没有可粘贴的内容。"));
        return;
      }
      const added = await api.addPastedDraft(conversation, bytes);
      setDraft(previous => ({ ...previous, attachments: [...(previous.attachments ?? []), added] }));
    } catch (error) { setFailure(errorMessage(error)); }
    finally { setCheckingPaste(false); }
  }

  return <>
    <form className="composer" onSubmit={send} onBlur={event => {
      if (!event.currentTarget.contains(event.relatedTarget)) setMenu(false);
    }}>
      {(failure || oversized) && <div className="inline-error" role="alert">{oversized
        ? t("Text too long. Shorten it and try again.", "内容太长，请缩短后再发。") : failure}</div>}
      {waitingForAssistants && <div className="ai-history-notice" role="status">
        {aiChat.loadingAssistants ? t("Loading assistants…", "正在读取助理…") : <>
          {t("Can't load assistants.", "暂时无法读取助理。")}
          <button type="button" className="text-button" onClick={aiChat.retryAssistants}>{t("Retry", "重试")}</button>
        </>}
      </div>}
      {assistant && !menu && <div className="ai-question-scope">
        <strong>{providerBrand(assistant.provider).label}{assistant.model_name && " · " + assistant.model_name}</strong>
        <span>{t("AI can search authorized chats. Use + to send only selected items.", "可按需跨会话检索已授权的普通聊天。点 + 只发送选定内容。")}</span>
      </div>}
      {ambiguous && <p className="inline-error" role="alert">{t("Two or more assistants share this name. Rename one in Settings.", "助理重名了，请在设置中修改名称。")}</p>}
      {menu && !waitingForAssistants && <AssistantMenu id={menuId} assistants={suggestions} active={menuIndex}
        choose={choose} settings={aiChat.settings} />}
      <div className="composer-box">
        {attachments.length > 0 && <div className="composer-drafts" role="list" aria-label={t("Unsent attachments", "待发附件")}>
          {attachments.map(item => <DraftAttachmentCard key={item.id} item={item} disabled={sending}
            onPreview={() => {
              if (desktop && item.media_kind === "image" && item.can_preview) {
                setFailure("");
                void api.openDraftImage(item.id).catch(error => {
                  const reason = isSourceChanged(error)
                    ? t("File changed. Remove it and add it again.", "文件已更改，请移除后重新添加。")
                    : errorMessage(error);
                  setFailure(reason);
                });
              } else {
                setPreviewId(item.id);
              }
            }} onRemove={() => removeAttachment(item.id)} />)}
        </div>}
        <ComposerInput inputRef={textarea} id={menuId + "-message"}
          label={assistant ? t("Ask AI", "问 AI") : t("Message", "消息")}
          sendLabel={sendLabel} sending={sending}
          sendDisabled={(!draft.trim() && attachments.length === 0) || waitingForAssistants || ambiguous || quoteUnavailable || oversized || checkingPaste || (!!assistant && (!view || !prompt))}
          variant="chat" attach={assistant ? {
            label: t("Pick specific messages or files for this question", "为本次提问选择消息或文件"),
            disabled: sending || !view || !prompt || oversized || !!attachments.length || !!request,
            onClick: () => void chooseInputs(),
          } : {
            label: attachLabel, disabled: preparing || sending,
            expanded: mobile ? undefined : toolsAnchor?.classList.contains("composer-plus") ?? false,
            onClick: event => mobile ? void pick("file") : openTools(event.currentTarget, [
              { label: t("Attach a file", "文件"), icon: <Paperclip size={18} />, action: () => void pick("file") },
              { label: t("Attach a folder", "文件夹"), icon: <FolderOpen size={18} />, action: () => void pick("folder") },
            ]),
          }}
          aria-autocomplete="list" aria-controls={menu ? menuId : undefined}
          aria-activedescendant={menu && activeOption ? menuId + "-" + menuIndex : undefined}
          onContextMenu={windows ? event => openEditMenu(event, pasteClipboardAttachment) : undefined}
          value={draft} onChange={event => {
            const value = event.target.value;
            setDraft(previous => ({ ...previous, text: value, nonce: undefined }));
            const input = event.nativeEvent as InputEvent;
            const typedAt = input.inputType === "insertText" && input.data === "@";
            setMenu((menu || typedAt) && !!assistantMention(value)?.editing);
            setMenuIndex(0);
          }}
          onPaste={event => {
            if (privateIntent && event.clipboardData.files.length) {
              event.preventDefault();
              setFailure(privateFileHint);
              return;
            }
            const pasted = Array.from(event.clipboardData.files);
            if (!pasted.length) return;
            event.preventDefault();
            if (sending || checkingPaste) return;
            const pending = clipboardFileCheck.current;
            clipboardFileCheck.current = undefined;
            void (async () => {
              if (!pending || !(await pending)) await preparePastedFiles(pasted);
            })();
          }}
          onKeyDown={event => {
            if (!privateIntent && windows && event.nativeEvent.isTrusted && event.ctrlKey && !event.altKey && !event.shiftKey
                && event.key.toLowerCase() === "v" && !event.repeat && !sending && !checkingPaste) {
              // Explorer's native file list may not reach the WebView's paste event.
              clipboardFileCheck.current = checkClipboardFiles();
            }
            if (menu && event.key === "Escape") {
              event.preventDefault();
              setMenu(false);
            }
            if (menu && suggestions.length > 0 && (event.key === "ArrowDown" || event.key === "ArrowUp")) {
              event.preventDefault();
              const step = event.key === "ArrowDown" ? 1 : -1;
              setMenuIndex(index => (index + step + suggestions.length) % suggestions.length);
            }
            if (menu && !mobile && event.key === "Enter" && !event.shiftKey) {
              // Never send an unfinished mention, even if no assistant matches.
              event.preventDefault();
              if (event.repeat) return;
              if (activeOption) choose(activeOption);
              else setMenu(false);
            }
          }} />
        {saved.quote && <div className="message-quote composer-quote"><Reply size={15} />
          {quote ? <span><strong>{displayName(quote.sender, remarks)}</strong> {quote.text === null ? quote.attachment?.name : messageSummary(quote.text, quote)}</span>
            : <span>{t("Message unavailable", "消息不可用")}</span>}
          <button className="icon-button" type="button" aria-label={t("Remove quote", "移除引用")} disabled={sending}
            onClick={() => setDraft(previous => ({ ...previous, quote: undefined, nonce: undefined }))}><X size={15} /></button>
        </div>}
        {preparing && <span className="drop-hint" role="status">{t("Preparing attachment…", "正在准备附件…")}</span>}
        {checkingPaste && <span className="drop-hint" role="status">{t("Checking image…", "正在检查图片…")}</span>}
      </div>
    </form>
    {previewItem && <DraftPreviewDialog item={previewItem} items={attachments}
      onSelect={setPreviewId} close={() => setPreviewId(undefined)} />}
    {view && request && <AiRequest view={view} draft={request.id} assistant={request.assistant} prompt={request.prompt}
      messages={page?.items ?? []} hasMore={page?.has_more ?? false} loading={loading} older={older} conversation={conversation}
      close={closeRequest} sent={() => {
        setDraft(previous => previous.text.trim() === request.text ? { ...previous, text: "", nonce: undefined } : previous);
        setRequest(undefined);
      }} />}
  </>;
}

function DraftAttachmentCard({ item, disabled, onPreview, onRemove }: {
  item: DraftAttachment; disabled: boolean; onPreview: () => void; onRemove: () => void;
}) {
  const [thumbFailed, setThumbFailed] = useState(false);
  const [stem, extension] = splitFileName(item.name);
  const imageThumb = item.media_kind === "image" && item.can_preview && !thumbFailed;
  const videoThumb = item.media_kind === "video" && item.can_preview && !thumbFailed;
  const iconFile = { id: item.id, name: item.name, kind: item.kind, size: item.size, sha256: "" };
  const subtitle = item.kind === "folder" ? t("Folder", "文件夹") : decimalSize(item.size);
  return <div className={"draft-card" + (item.error ? " draft-card-invalid" : "")} role="listitem">
    <button type="button" className="draft-card-main" onClick={onPreview} title={item.error ? `${item.name}\n${errorMessage(item.error)}` : item.name}
      aria-label={t("Preview attachment", "预览附件") + " " + item.name}>
      <span className="draft-card-thumb" aria-hidden="true">
        {imageThumb ? <img src={api.draftMediaUrl(item.id, "thumbnail")} alt="" onError={() => setThumbFailed(true)} />
          : videoThumb ? <>
            <video src={api.draftMediaUrl(item.id) + "#t=0.1"} muted playsInline preload="metadata" onError={() => setThumbFailed(true)} />
            <span className="draft-video-badge"><Play size={12} fill="currentColor" /></span>
          </>
            : <FileIcon file={iconFile} />}
      </span>
      <span className="draft-card-info">
        <span className="file-name draft-card-name" dir="ltr">
          <strong dir="auto">{stem}</strong>{extension && <strong>{extension}</strong>}
        </span>
        {item.error
          ? <small className="draft-card-error" role="alert"><CircleAlert size={12} aria-hidden="true" /><span>{errorMessage(item.error)}</span></small>
          : <small className="draft-card-meta">{subtitle}</small>}
      </span>
    </button>
    <button type="button" className="icon-button draft-card-remove" disabled={disabled}
      aria-label={t("Remove attachment", "移除附件") + " " + item.name} title={t("Remove", "移除")}
      onClick={onRemove}><X size={14} /></button>
  </div>;
}

function DraftPreviewDialog({ item, items, onSelect, close }: {
  item: DraftAttachment; items: DraftAttachment[]; onSelect: (id: string) => void; close: () => void;
}) {
  const index = items.findIndex(entry => entry.id === item.id);
  const previous = index > 0 ? items[index - 1] : undefined;
  const next = index >= 0 && index < items.length - 1 ? items[index + 1] : undefined;
  const [zoom, setZoom] = useState(100);
  const [failed, setFailed] = useState(false);
  const isImage = item.media_kind === "image" && item.can_preview;
  const isVideo = item.media_kind === "video" && item.can_preview;
  const iconFile = { id: item.id, name: item.name, kind: item.kind, size: item.size, sha256: "" };
  const ext = splitFileName(item.name)[1].slice(1).toUpperCase();
  const typeLabel = item.kind === "folder" ? t("Folder (sent as ZIP)", "文件夹（以 ZIP 发送）")
    : ext ? `${ext} ${t("file", "文件")}` : t("File", "普通文件");

  useEffect(() => {
    setZoom(100);
    setFailed(false);
  }, [item.id]);

  return <Dialog title={t("Attachment preview", "附件预览")} className={isImage || isVideo ? "media-viewer" : "draft-file-preview"} close={close}
    onKeyDown={event => {
      if (event.defaultPrevented || (event.target instanceof Element && event.target.closest("video, input, .media-viewer-stage"))) return;
      const target = event.key === "ArrowLeft" ? previous : event.key === "ArrowRight" ? next : undefined;
      if (target) { event.preventDefault(); onSelect(target.id); }
    }}>
    {item.error && <p className="inline-error" role="alert">{errorMessage(item.error)}</p>}
    {isImage || isVideo ? <>
      <div className="media-viewer-stage" data-ready={!failed ? "" : undefined}
        tabIndex={zoom > 100 ? 0 : undefined} aria-label={zoom > 100 ? t("Pan zoomed image", "拖动放大的图片") : undefined}>
        {failed ? <div className="media-viewer-placeholder">
          <p role="status">{t("Can’t preview this file.", "无法预览此文件。")}</p>
        </div> : isVideo ? <video key={item.id} src={api.draftMediaUrl(item.id)} controls controlsList="nodownload noremoteplayback"
          playsInline preload="metadata" disablePictureInPicture aria-label={item.name} onError={() => setFailed(true)} />
          : <div className="media-viewer-image" style={{ width: zoom + "%", height: zoom + "%" }}>
            <img key={item.id} src={api.draftMediaUrl(item.id)} alt={item.name} onError={() => setFailed(true)} />
          </div>}
      </div>
      {isImage && !failed && <label className="media-zoom">{t("Zoom", "缩放")}
        <input type="range" min={100} max={300} step={25} value={zoom} onChange={event => setZoom(Number(event.target.value))} />
        <span>{zoom}%</span>
      </label>}
    </> : <div className="draft-file-meta-card">
      <FileIcon file={iconFile} />
      <div className="draft-file-meta-body">
        <strong title={item.name}>{item.name}</strong>
        <p className="muted">{typeLabel} · {decimalSize(item.size)}</p>
      </div>
    </div>}
    {(isImage || isVideo || items.length > 1) && <div className="media-viewer-footer">
      {isImage || isVideo ? <strong title={item.name}>{item.name}</strong> : <span>{index + 1} / {items.length}</span>}
      {items.length > 1 && <div className="media-nav">
        <button className="icon-button" type="button" title={t("Previous", "上一个")} aria-label={t("Previous", "上一个")}
          disabled={!previous} onClick={() => { if (previous) onSelect(previous.id); }}><ChevronLeft size={20} /></button>
        <button className="icon-button" type="button" title={t("Next", "下一个")} aria-label={t("Next", "下一个")}
          disabled={!next} onClick={() => { if (next) onSelect(next.id); }}><ChevronRight size={20} /></button>
      </div>}
    </div>}
  </Dialog>;
}
