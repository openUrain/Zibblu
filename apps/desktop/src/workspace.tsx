import { FloatingField } from "./floating-field";
import { getVersion } from "@tauri-apps/api/app";
import { listen } from "@tauri-apps/api/event";
import {
  AddressBook, ArrowRight, Bot, CircleUserRound, FolderOpen, HardDrive, Info, LogOut, Menu, MessageCircle, MessageSquare,
  Devices, ExternalLink, Monitor, RefreshCw, Settings, UserRoundPlus, UsersRound, X,
  ChevronLeft, ChevronRight, UserRound,
} from "./icons";
import { useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import type { FormEvent, ReactNode } from "react";
import { ai, builtinAssistantId, hasCatalog, routeAiDrop } from "./ai-api";
import { useChatAiHistory } from "./chat-ai-history";
import { AssistantSettings, builtinAssistantName, useAssistantDirectory, useBuiltinRemark } from "./ai";
import { AiTermsDialog, aiTermsLabel } from "./ai-terms";
import { BuiltinAssistant } from "./builtin-assistant";
import { StorageSettings } from "./storage-settings";
import { RecoveryEmailSettings } from "./account-recovery";
import { api, errorMessage, isExpired } from "./api";
import type { AddDraftsResult, CloseAction, Conversation, ConversationRequest, Device, Directory, Draft, DropOffer, Profile, Session, SettingsCover, SyncUpdate, Transfer, User } from "./api";
import { Blank, Brand, Choice, Dialog, GroupAvatar, People, PersonAvatar, SegmentedControl, ServerClockOffset, chatName, ChatTime, displayName } from "./common";
import { orderContacts } from "./contact-order";
import { actions, appLanguage, forwardNotice, savedLabel, t } from "./locale";
import { STATUS_DELAY_MS, useDelayedStatus } from "./use-delayed-status";
import type { AppLanguage } from "./locale";
import { ChatList, ChatView } from "./chat";
import { FilesView } from "./files";
import { exclusivePrivateRoom, NearbyDevices, PrivateChatView, PrivateInvitationOverlay, PrivateTargets, privateSessionActive, usePrivateRooms } from "./private-chat";
import { ScanQr, ShareQr } from "./qr";
import { AddContact } from "./add-contact";
import type { SharedCode } from "./qr";
import { AssistantContact, ProfileView, SettingsProfileCover } from "./profile";
import { useMenu, useMenuAnchor, useRowMenu } from "./context-menu";
import { CloseActionChoices, WindowControls, WindowDrag, windows } from "./window-chrome";
import { useMobileSplit, useMobileBack } from "./ios";
import { android, desktop, fullClient, ios, mobile } from "./platform";
import { WorkspaceSearchField } from "./workspace-search";
import { PrivacyScene } from "./settings-scenes";
import { ChatHistoryCache } from "./chat-history-cache";
import { ImageCache, ProfileCache } from "./workspace-cache";
import { WorkspaceImages } from "./workspace-image";

const pages = [
  { name: "Chats", Icon: MessageSquare }, { name: "Contacts", Icon: AddressBook },
  { name: "Files", Icon: FolderOpen },
] as const;
type Navigation = typeof pages[number]["name"] | "Me" | "Settings";
const tabLabel = (name: typeof pages[number]["name"] | "Me") =>
  ({ Chats: t("Chats", "聊天"), Contacts: t("Contacts", "联系人"), Files: t("Files", "文件"), Me: t("Me", "我的") })[name];
const hour = 60 * 60 * 1000;
const currentHour = () => Math.floor(Date.now() / hour) * hour;

export function Workspace({ session: signedIn, privateQuiet, setPrivateQuiet, closeAction, setCloseAction, language, setLanguage, signedOut }: {
  session: Session; signedOut: (notice?: string) => void;
  privateQuiet: boolean; setPrivateQuiet: (quiet: boolean) => Promise<void>;
  closeAction?: CloseAction; setCloseAction: (action: CloseAction) => Promise<void>;
  language: AppLanguage; setLanguage: (language: AppLanguage) => Promise<void>;
}) {
  const [directory, setDirectory] = useState<Directory>({ contacts: [], conversations: [], pending_contacts: [], remarks: {}, names: {}, avatars: {}, read_receipts: false });
  const session = useMemo(() => directory.own_handle && directory.own_handle !== signedIn.user.handle
    ? { ...signedIn, user: { ...signedIn.user, handle: directory.own_handle } } : signedIn,
  [signedIn, directory.own_handle]);
  const [nav, setNav] = useState<Navigation>("Chats");
  const [openAssistants, setOpenAssistants] = useState(false);
  const [settingsVisible, setSettingsVisible] = useState(false);
  const wideMobile = useMobileSplit();
  const narrowChat = useSyncExternalStore(subscribeWindowWidth, () => narrowWindow.matches);
  const openMenu = useMenu();
  const menuAnchor = useMenuAnchor();
  const railMenu = useRef<HTMLButtonElement>(null);
  const [about, setAbout] = useState(false);
  const aiDirectory = useAssistantDirectory();
  const { assistants } = aiDirectory;
  const [deletingChat, setDeletingChat] = useState<Conversation>();
  const [deleteBusy, setDeleteBusy] = useState(false);
  const [deleteError, setDeleteError] = useState("");
  const [allConversations, setAllConversations] = useState<Conversation[]>([]);
  const [assistantChat, setAssistantChat] = useState<Conversation>();
  const [assistantRemark, setAssistantRemark] = useBuiltinRemark(session.server, session.user.id);
  const assistantAvailable = fullClient && !!assistantChat;
  const assistantContact = useMemo(() => assistantAvailable
    ? { id: builtinAssistantId, handle: builtinAssistantName() } : undefined, [assistantAvailable, language]);
  const [sourceFocus, setSourceFocus] = useState<{ conversation: string; seq: number }>();
  const [historyCache] = useState(() => new ChatHistoryCache());
  const [profiles] = useState(() => new ProfileCache());
  const [images] = useState(() => new ImageCache());
  useLayoutEffect(() => {
    historyCache.retain(new Set(directory.conversations.map(chat => chat.id)));
  }, [directory.conversations, historyCache]);
  const [recalled, setRecalled] = useState<ReadonlySet<number>>(new Set());
  const [hidden, setHidden] = useState<ReadonlySet<number>>(new Set());
  const [drafts, setDrafts] = useState<Record<string, Draft>>({});
  const [profile, setProfile] = useState<User>();
  const [selectedContact, setSelectedContact] = useState<{ id: string; narrowDetail: boolean }>();
  const [quickProfile, setQuickProfile] = useState<{ user: User; point: { x: number; y: number }; fromContacts?: boolean }>();
  const profilePoint = useRef({ x: 0, y: 0 });
  const profileTrigger = useRef<HTMLElement>(null);
  const refreshInFlight = useRef<Promise<void> | null>(null);
  const syncRetryDelay = useRef(0);
  const appliedRevision = useRef(0);
  const [clockOffset, setClockOffset] = useState(0);
  const [avatarValidated, setAvatarValidated] = useState(currentHour);
  const [selected, setSelected] = useState<string>();
  const aiHistory = useChatAiHistory(selected);
  const [chatPage, setChatPage] = useState<{ id: string; page: "details" | "search" }>();
  const [mobileChat, setMobileChat] = useState(false);
  const [privateView, setPrivateView] = useState<{ id: string; conversation?: string | null }>();
  const privateSelection = useRef(0);
  const [privateTargets, setPrivateTargets] = useState<Conversation>();
  const [nearby, setNearby] = useState(false);
  const [shareCode, setShareCode] = useState<SharedCode>();
  const [scanning, setScanning] = useState(false);
  const { rooms: privateRooms, prompt, forget: forgetPrivate } = usePrivateRooms();
  const exclusiveRoom = nav === "Chats" && exclusivePrivateRoom(privateRooms, directory.conversations.find(chat => chat.id === selected));
  const privateId = privateView?.id ?? (exclusiveRoom ? exclusiveRoom.id : undefined);
  const privateOpen = privateId !== undefined;
  const [revision, setRevision] = useState(0);
  const [latestAiSeq, setLatestAiSeq] = useState(0);
  const [connection, setConnection] = useState<"Connecting" | "Connected" | "Reconnecting">("Connecting");
  const [transfers, setTransfers] = useState<Transfer[]>([]);
  const [failure, setFailure] = useState(session.notice ? errorMessage(session.notice) : "");
  const [syncProblem, setSyncProblem] = useState("");
  const [sendFailures, setSendFailures] = useState<number[]>([]);
  const nextFailure = useRef(0);
  const visibleFailure = sendFailures[0];
  useEffect(() => {
    if (visibleFailure === undefined) return;
    const timer = window.setTimeout(() => setSendFailures(queue => queue.slice(1)), 5000);
    return () => window.clearTimeout(timer);
  }, [visibleFailure]);
  const [viewerSentNotice, setViewerSentNotice] = useState<{ sent: number; queued: number }>();
  useEffect(() => {
    if (!viewerSentNotice) return;
    const timer = window.setTimeout(() => setViewerSentNotice(undefined), 4000);
    return () => window.clearTimeout(timer);
  }, [viewerSentNotice]);
  const [toast, setToast] = useState<{ id: number; text: string; tone: "status" | "error" }>();
  const notify = useCallback((text: string, tone: "status" | "error" = "status") => {
    setToast({ id: Date.now() + Math.random(), text, tone });
  }, []);
  useEffect(() => {
    if (!toast) return;
    const timer = window.setTimeout(() => setToast(undefined), toast.tone === "error" ? 5000 : 3000);
    return () => window.clearTimeout(timer);
  }, [toast]);
  const [newChat, setNewChat] = useState(false);
  const [newContact, setNewContact] = useState(false);
  const [sendingChats, setSendingChats] = useState<ReadonlySet<string>>(new Set());
  const sendingChatsRef = useRef<Set<string>>(new Set());
  const [leaving, setLeaving] = useState(false);
  const signingOut = useRef(false);
  const previewAccess = useMemo(() => {
    const conversations = new Map(directory.conversations.map(chat => [chat.id, chat.joined_after ?? null]));
    return (id: string, seq: number) => {
      const cutoff = conversations.get(id);
      if (cutoff === undefined || recalled.has(seq) || hidden.has(seq)) return;
      if (cutoff === null || seq > cutoff) return "cached" as const;
    };
  }, [directory.conversations, recalled, hidden]);

  useLayoutEffect(() => {
    const people = new Set(directory.contacts.map(user => user.id));
    profiles.retain(key => {
      const [id, relation] = key.split("/");
      return relation === "own" ? id === session.user.id : people.has(id);
    });
    images.retain(key => {
      const [type, id, version] = key.split("/");
      if (type === "avatar") return directory.avatars[id] === version;
      if (type === "cover") return (id === session.user.id || people.has(id))
        && profiles.get(id + (id === session.user.id ? "/own" : "/contact"))?.profile.cover === version;
      if (type === "upload-cover") return transfers.some(transfer => transfer.direction === "upload"
        && transfer.conversation_id === id && transfer.attachment.id === version && transfer.status !== "complete");
      return previewAccess(id, Number(version)) === "cached";
    });
  }, [directory.contacts, directory.avatars, previewAccess, images, profiles, session.user.id, transfers]);
  useLayoutEffect(() => () => {
    profiles.retain(() => false);
    images.retain(() => false);
  }, [profiles, images]);

  useEffect(() => {
    if (!ios) return;
    function clearPrivateView() {
      privateSelection.current += 1;
      setPrivateView(undefined);
      setPrivateTargets(undefined);
      setScanning(false);
      setNearby(false);
      setShareCode(code => code?.kind === "private" ? undefined : code);
      setDrafts(previous => Object.fromEntries(Object.entries(previous).filter(([key]) => !key.startsWith("private/"))));
    }
    const invalidated = listen("ios-private-reset", clearPrivateView);
    const visibility = () => { if (document.hidden) clearPrivateView(); };
    document.addEventListener("visibilitychange", visibility);
    return () => {
      document.removeEventListener("visibilitychange", visibility);
      void invalidated.then(unlisten => unlisten());
    };
  }, []);

  function openProfile(user: User) {
    if (desktop) {
      setQuickProfile({ user, point: profilePoint.current });
      return;
    }
    openDetails(user);
  }

  const directoryContact = directory.contacts.find(person => person.id === selectedContact?.id);
  const quickContact = quickProfile && directory.contacts.find(person => person.id === quickProfile.user.id);
  const selectedAssistant = assistantAvailable && selectedContact?.id === builtinAssistantId;
  const invalidateContact = useCallback((id: string) => {
    profiles.retain(key => !key.startsWith(id + "/"));
    images.retain(key => !key.startsWith("cover/" + id + "/"));
    setSelectedContact(current => current?.id === id ? undefined : current);
    setQuickProfile(current => current?.fromContacts && current.user.id === id ? undefined : current);
  }, [profiles, images]);
  useEffect(() => {
    if (selectedContact && !directoryContact && !selectedAssistant) invalidateContact(selectedContact.id);
  }, [selectedContact, directoryContact, selectedAssistant, invalidateContact]);
  useEffect(() => {
    if (!quickProfile?.fromContacts || quickContact) return;
    invalidateContact(quickProfile.user.id);
    requestAnimationFrame(() => {
      if (document.activeElement === document.body) {
        document.querySelector<HTMLInputElement>('.contacts-screen input[type="search"]')?.focus({ preventScroll: true });
      }
    });
  }, [quickProfile, quickContact, invalidateContact]);

  function openContactCard(user: User) {
    setQuickProfile({ user, point: profilePoint.current, fromContacts: true });
  }

  function openDetails(user: User) {
    if (desktop && nav === "Contacts") {
      setSelectedContact({ id: user.id, narrowDetail: true });
      requestAnimationFrame(() => {
        document.querySelector<HTMLButtonElement>(
          `.contacts-layout > [data-contact-detail="${CSS.escape(user.id)}"] .profile-header button`,
        )?.focus({ preventScroll: true });
      });
      return;
    }
    if (document.activeElement instanceof HTMLElement) profileTrigger.current = document.activeElement;
    setProfile(user);
  }

  function closeProfile() {
    const trigger = profileTrigger.current;
    setProfile(undefined);
    requestAnimationFrame(() => {
      if (trigger?.isConnected) trigger.focus({ preventScroll: true });
    });
  }

  function closeContactDetails(id: string) {
    const narrow = window.matchMedia("(max-width: 740px)").matches;
    setSelectedContact(current => {
      if (current?.id !== id) return current;
      return narrow ? { id, narrowDetail: false } : undefined;
    });
    requestAnimationFrame(() => {
      const row = document.querySelector<HTMLButtonElement>(`.contacts-screen [data-contact-id="${CSS.escape(id)}"]`);
      const list = row?.closest(".contacts-list");
      if (row && list) {
        const rowBounds = row.getBoundingClientRect();
        const listBounds = list.getBoundingClientRect();
        const stickyHeader = Number.parseFloat(getComputedStyle(list).scrollPaddingBlockStart) || 0;
        if (rowBounds.top >= listBounds.top + stickyHeader && rowBounds.bottom <= listBounds.bottom) {
          row.focus({ preventScroll: true });
          return;
        }
      }
      document.querySelector<HTMLInputElement>('.contacts-screen input[type="search"]')?.focus({ preventScroll: true });
    });
  }

  function profileEdited(id: string, patch: Partial<Profile>) {
    setDirectory(previous => {
      const next = { ...previous, names: { ...previous.names }, avatars: { ...previous.avatars }, remarks: { ...previous.remarks } };
      if (patch.user?.id === session.user.id) next.own_handle = patch.user.handle;
      if (patch.display_name !== undefined) {
        if (patch.display_name) next.names[id] = patch.display_name;
        else delete next.names[id];
      }
      if (patch.avatar) next.avatars[id] = patch.avatar;
      if (patch.notes) {
        if (patch.notes.remark) next.remarks[id] = patch.notes.remark;
        else delete next.remarks[id];
      }
      return next;
    });
  }

  const setDraft = useCallback((key: string, change: (draft: Draft) => Draft) => {
    setDrafts(previous => {
      const next = change(previous[key] ?? { text: "" });
      const attachments = next.attachments?.length ? next.attachments : undefined;
      const cleaned = attachments === next.attachments ? next : { ...next, attachments };
      if (cleaned.text || cleaned.quote || cleaned.attachments?.length) return { ...previous, [key]: cleaned };
      if (!previous[key]) return previous;
      const remaining = { ...previous };
      delete remaining[key];
      return remaining;
    });
  }, []);

  const appendDraftResult = useCallback((conversation: string, result: AddDraftsResult) => {
    if (result.added.length > 0) {
      setDraft(conversation, previous => {
        const existing = previous.attachments ?? [];
        const seen = new Set(existing.map(item => item.id));
        const added = result.added.filter(item => !seen.has(item.id));
        return added.length ? { ...previous, attachments: [...existing, ...added] } : previous;
      });
    }
    if (result.errors.length > 0) {
      setFailure(result.errors.map(errorMessage).join("\n"));
    }
  }, [setDraft]);

  useEffect(() => {
    const connected = new Set(privateRooms.filter(room => fullClient ? privateSessionActive(room) : room.phase === "connected").map(room => "private/" + room.id));
    setDrafts(previous => {
      const expired = Object.keys(previous).filter(key => key.startsWith("private/") && !connected.has(key));
      if (!expired.length) return previous;
      const next = { ...previous };
      expired.forEach(key => delete next[key]);
      return next;
    });
  }, [privateRooms]);

  const apply = useCallback((update: SyncUpdate) => {
    if (signingOut.current || update.revision < appliedRevision.current) return;
    appliedRevision.current = update.revision;
    setDirectory(previous => mergeDirectory(previous, update.directory));
    setAssistantChat(update.assistant_chat);
    const offset = update.server_now - Date.now();
    setClockOffset(previous => Math.abs(previous - offset) < 250 ? previous : offset);
    setRecalled(previous => previous.size === update.recalled.length && update.recalled.every(seq => previous.has(seq)) ? previous : new Set(update.recalled));
    setHidden(previous => update.deleted.every(seq => previous.has(seq)) ? previous : new Set([...previous, ...update.deleted]));
    setRevision(update.revision);
    setLatestAiSeq(update.latest_ai_seq);
  }, []);

  const refreshLocal = useCallback(() => api.localUpdate().then(apply).catch(() => {}), [apply]);

  const refresh = useCallback(() => {
    const local = refreshLocal();
    if (refreshInFlight.current) return refreshInFlight.current;
    const sync = async () => {
      await local;
      try {
        apply(await api.sync());
        setAvatarValidated(currentHour());
        syncRetryDelay.current = 0;
        setConnection("Connected");
        setSyncProblem("");
      } catch (error) {
        if (isExpired(error)) {
          if (!signingOut.current) {
            signingOut.current = true;
            signedOut(errorMessage(error));
          }
        } else {
          if (fullClient) syncRetryDelay.current = Math.min(syncRetryDelay.current * 2 || 1700, 6800);
          setConnection("Reconnecting");
          if (typeof error === "object" && error !== null && "status" in error && error.status === 409) {
            setSyncProblem(t("This device's sync position is no longer valid. Keep this profile and sign in from a new data directory.",
              "此设备的同步位置已失效。请保留当前资料，使用新的数据目录登录。"));
          }
          void refreshLocal();
        }
      } finally {
        refreshInFlight.current = null;
      }
    };
    refreshInFlight.current = sync();
    return refreshInFlight.current;
  }, [apply, refreshLocal, signedOut]);

  useEffect(() => {
    const updated = listen("message-outbox-changed", () => void refreshLocal());
    const aiUpdated = listen("zibblu-ai-changed", () => void refreshLocal());
    return () => { void updated.then(unlisten => unlisten()); void aiUpdated.then(unlisten => unlisten()); };
  }, [refreshLocal]);

  useEffect(() => {
    const sent = listen<{ sent: number; queued: number }>("viewer-media-sent", event => {
      void refreshLocal();
      void api.transfers().then(setTransfers).catch(() => {});
      if (event.payload.sent || event.payload.queued) setViewerSentNotice(event.payload);
    });
    return () => { void sent.then(unlisten => unlisten()); };
  }, [refreshLocal]);

  const changed = useCallback(() => {
    return api.transfers().then(setTransfers).catch(error => setFailure(errorMessage(error)));
  }, []);

  useEffect(() => {
    const updated = listen("zibblu-chat-changed", () => {
      void refreshLocal();
      void changed();
    });
    return () => { void updated.then(unlisten => unlisten()); };
  }, [refreshLocal, changed]);

  useEffect(() => {
    if (nav !== "Settings") return;
    let current = true;
    void api.membershipConversations()
      .then(list => { if (current) setAllConversations(list); })
      .catch(() => {});
    return () => { current = false; };
  }, [nav, revision]);

  useEffect(() => {
    let closed = false;
    let polling = false;
    let poll: number | undefined;
    async function syncLoop() {
      if (closed || polling) return;
      polling = true;
      await refresh();
      polling = false;
      const retry = syncRetryDelay.current;
      if (!closed) poll = window.setTimeout(syncLoop, retry ? retry + Math.random() * 500 : 1700);
    }
    function online() {
      if (!fullClient) {
        void refresh();
        return;
      }
      window.clearTimeout(poll);
      void syncLoop();
    }
    window.addEventListener("online", online);
    if (android) window.addEventListener("zibblu-android-resume", online);
    void syncLoop();
    return () => {
      closed = true;
      window.clearTimeout(poll);
      window.removeEventListener("online", online);
      if (android) window.removeEventListener("zibblu-android-resume", online);
    };
  }, [refresh]);

  useEffect(() => {
    let closed = false;
    let poll: number | undefined;
    async function transferLoop() {
      try {
        const active = await api.transfers();
        if (!closed) setTransfers(active);
        const notices = await api.takeSendFailureNotices();
        if (!closed && notices) {
          const received = Array.from({ length: notices }, () => nextFailure.current++);
          setSendFailures(queue => [...queue, ...received]);
        }
      } catch (error) {
        if (!closed) setFailure(errorMessage(error));
      }
      if (!closed) poll = window.setTimeout(transferLoop, 450);
    }
    void transferLoop();
    return () => { closed = true; window.clearTimeout(poll); };
  }, []);

  const active = directory.conversations.find(chat => chat.id === selected);
  const builtinActive = !!assistantChat && selected === builtinAssistantId;
  const pairedPrivate = !!active && (privateView?.conversation === active.id || (!privateView && !!exclusiveRoom));
  const availablePrivate = active && privateRooms.find(room => room.conversation === active.id);
  const activeId = nav === "Chats" && !privateOpen && !profile && !quickProfile ? active?.id : undefined;
  useEffect(() => {
    const drop = listen<DropOffer>("attachment-drop", event => {
      if (privateOpen) {
        void api.cancelAttachmentOffer(event.payload.ticket).catch(() => {});
        return;
      }
      const chatVisible = mobileChat || !window.matchMedia("(max-width: 740px)").matches;
      if (chatVisible && (activeId || builtinActive && nav === "Chats" && !profile && !quickProfile) && routeAiDrop(event.payload.ticket)) return;
      if (activeId && chatVisible) {
        setFailure("");
        void api.addDroppedFiles(activeId, event.payload.ticket)
          .then(result => appendDraftResult(activeId, result))
          .catch(error => setFailure(errorMessage(error)));
      } else {
        void api.cancelAttachmentOffer(event.payload.ticket).catch(() => {});
        setFailure(t("Open a chat before dropping a file or folder.", "请先打开会话，再拖入文件或文件夹。"));
      }
    });
    const error = listen<string>("attachment-drop-error", event => {
      if (!privateOpen) setFailure(errorMessage(event.payload));
    });
    return () => { void drop.then(unlisten => unlisten()); void error.then(unlisten => unlisten()); };
  }, [activeId, builtinActive, nav, profile, quickProfile, mobileChat, privateOpen, appendDraftResult]);

  useEffect(() => {
    if (!desktop) return;
    const status = listen<boolean>("zibblu-settings-window", ({ payload }) => setSettingsVisible(payload));
    const receipts = listen<boolean>("zibblu-read-preference", ({ payload }) => {
      setDirectory(previous => ({ ...previous, read_receipts: payload }));
      void refresh();
    });
    return () => { void status.then(stop => stop()); void receipts.then(stop => stop()); };
  }, [refresh]);

  function navigate(page: Navigation, assistants = false) {
    if (desktop && page === "Settings") {
      void api.openUtility("settings", assistants).catch(error => setFailure(errorMessage(error)));
      return;
    }
    privateSelection.current += 1;
    setProfile(undefined);
    setOpenAssistants(assistants);
    setPrivateView(undefined);
    setNav(page);
    if (page === "Chats") setMobileChat(false);
  }

  function selectChat(id: string, page?: "details" | "search") {
    setSourceFocus(undefined);
    const target = directory.conversations.find(chat => chat.id === id);
    const room = exclusivePrivateRoom(privateRooms, target);
    if (room) {
      showPrivate(room.id, id);
      return;
    }
    if (privateView?.conversation === id && !page) {
      setMobileChat(true);
      return;
    }
    if (target?.manual_unread) {
      void api.setConversationManualUnread(id, false).then(() => refreshLocal()).catch(() => {});
    }
    privateSelection.current += 1;
    setProfile(undefined);
    setPrivateView(undefined);
    setSelected(id);
    setChatPage(page ? { id, page } : undefined);
    setNav("Chats");
    setMobileChat(true);
  }

  useEffect(() => {
    const source = listen<[string, number]>("zibblu-source-open", ({ payload: [conversation, seq] }) => {
      const target = directory.conversations.find(chat => chat.id === conversation);
      if (!target || exclusivePrivateRoom(privateRooms, target)) {
        setFailure(t("Source unavailable.", "来源不可用。"));
        return;
      }
      selectChat(conversation);
      setQuickProfile(undefined);
      setSourceFocus({ conversation, seq });
    });
    const settings = fullClient && listen("zibblu-open-builtin-settings", () => navigate("Settings", true));
    return () => { void source.then(stop => stop()); if (settings) void settings.then(stop => stop()); };
  }, [directory.conversations, privateRooms, privateView]);

  const showPrivate = useCallback((id: string, conversation?: string | null) => {
    privateSelection.current += 1;
    if (conversation) setSelected(conversation);
    setProfile(undefined);
    setChatPage(undefined);
    setNav("Chats");
    setPrivateView({ id, conversation });
    setMobileChat(true);
  }, []);

  useEffect(() => {
    const accepted = listen<{ id: string; conversation: string | null }>("private-invitation-accepted", ({ payload }) => {
      setPrivateTargets(undefined);
      setNearby(false);
      setShareCode(undefined);
      setScanning(false);
      setNewChat(false);
      setNewContact(false);
      setProfile(undefined);
      setQuickProfile(undefined);
      showPrivate(payload.id, payload.conversation);
    });
    return () => { void accepted.then(unlisten => unlisten()); };
  }, [showPrivate]);

  function selectPrivate(id: string) {
    showPrivate(id, privateRooms.find(room => room.id === id)?.conversation);
  }

  async function startPrivate(chat: Conversation, invited: string[]) {
    const selection = privateSelection.current;
    const id = await api.startPrivate(chat.id, invited);
    setPrivateTargets(undefined);
    if (selection === privateSelection.current) showPrivate(id, chat.id);
  }

  async function invitePrivate(chat: Conversation) {
    const selection = privateSelection.current;
    try {
      const { rooms } = await api.privateRooms();
      if (selection !== privateSelection.current) return;
      const existing = rooms.find(room => room.conversation === chat.id
        && room.phase !== "ended" && room.phase !== "missed" && room.phase !== "failed");
      if (existing) showPrivate(existing.id, chat.id);
      else if (chat.title) setPrivateTargets(chat);
      else await startPrivate(chat, chat.members.filter(person => person.id !== session.user.id).map(person => person.id));
    } catch (error) {
      setFailure(errorMessage(error));
    }
  }

  async function showPrivateCode(id: string) {
    const selection = privateSelection.current;
    const code = await api.privateCode(id);
    if (selection !== privateSelection.current) return;
    setShareCode({ kind: "private", name: t("Private chat QR code", "私密聊天二维码"),
      value: JSON.stringify(code), expiresAt: code.expires_at });
  }

  async function createPrivateCode() {
    try {
      const id = await api.startPrivate(null, [], true);
      selectPrivate(id);
      await showPrivateCode(id);
    } catch (error) { setFailure(errorMessage(error)); }
  }

  async function create(request: ConversationRequest) {
    const id = await api.create(request);
    selectChat(id);
    setNewChat(false);
    await refresh();
  }

  async function reopenHiddenGroup(id: string) {
    await api.unhideConversation(id);
    await refresh();
    selectChat(id);
  }

  async function hide(conversation: string, seq: number) {
    await api.hideMessage(conversation, seq);
    setHidden(previous => new Set(previous).add(seq));
    setDraft(conversation, previous => previous.quote?.seq === seq ? { ...previous, quote: undefined, nonce: undefined } : previous);
    changed();
    await refreshLocal();
  }

  async function removeHistory(conversation: string, entire: boolean) {
    if (entire) await api.deleteConversation(conversation);
    else await api.clearHistory(conversation);
    historyCache.discard(conversation);
    setDraft(conversation, previous => entire ? { text: "" } : { ...previous, quote: undefined, nonce: undefined });
    aiHistory.clear(conversation);
    if (entire) {
      setSelected(previous => previous === conversation ? undefined : previous);
      setChatPage(undefined);
      setMobileChat(false);
    }
    await refreshLocal();
    void changed();
  }

  async function pickAttachments(conversation: string, kind: "file" | "folder") {
    setFailure("");
    try {
      const result = await api.pickDraftAttachments(conversation, kind);
      if (result) appendDraftResult(conversation, result);
    } catch (error) { setFailure(errorMessage(error)); }
  }

  async function pasteFiles(conversation: string) {
    const result = await api.addClipboardFiles(conversation);
    if (!result) return false;
    appendDraftResult(conversation, result);
    return true;
  }

  const beginSending = useCallback((conversation: string) => {
    if (sendingChatsRef.current.has(conversation)) return false;
    sendingChatsRef.current.add(conversation);
    setSendingChats(new Set(sendingChatsRef.current));
    return true;
  }, []);

  const endSending = useCallback((conversation: string) => {
    if (!sendingChatsRef.current.delete(conversation)) return;
    setSendingChats(new Set(sendingChatsRef.current));
  }, []);

  async function switchAccount() {
    if (signingOut.current) return;
    signingOut.current = true;
    setLeaving(true);
    try { await api.switchAccount(); signedOut(); }
    catch (error) {
      setLeaving(false);
      signingOut.current = false;
      setFailure(errorMessage(error));
    }
  }

  async function signOut() {
    if (signingOut.current) return;
    signingOut.current = true;
    setLeaving(true);
    try { await api.logout(); signedOut(); }
    catch (error) { signedOut(errorMessage(error)); }
  }

  const names = useMemo(() => ({ ...directory.names, ...directory.remarks, [builtinAssistantId]: assistantRemark }),
    [directory.names, directory.remarks, assistantRemark]);
  const connected = connection === "Connected";
  const invitation = privateRooms.find(room => room.id === prompt && room.id !== privateId);
  const attention: Partial<Record<Navigation, string>> = {
    Chats: directory.conversations.some(chat => !chat.muted && (chat.unread > 0 || chat.manual_unread)) ? t("Unread messages", "有未读消息") : undefined,
    Contacts: directory.pending_contacts.some(request => request.incoming) ? t("Pending contact requests", "有待处理的联系人申请") : undefined,
  };

  const conversationOpen = nav === "Chats" && mobileChat && (!!active || builtinActive || privateOpen);
  function backFromChat() {
    privateSelection.current += 1;
    if (privateOpen) setPrivateView(undefined);
    if (fullClient && privateOpen) setSelected(undefined);
    setMobileChat(false);
  }
  function returnToNormal() {
    privateSelection.current += 1;
    setPrivateView(undefined);
    setMobileChat(pairedPrivate);
  }
  function privateClosed(id: string, selection: number, invalidated?: boolean) {
    setDraft("private/" + id, () => ({ text: "" }));
    forgetPrivate(id);
    if (selection !== privateSelection.current) return;
    if (fullClient && invalidated) setFailure(t("The private session ended. Send a new invitation to reconnect.", "私密会话已结束。如需继续，请重新发送邀请。"));
    setShareCode(code => code?.kind === "private" ? undefined : code);
    returnToNormal();
  }
  useMobileBack(conversationOpen && !wideMobile ? backFromChat : undefined);
  const splitProfile = wideMobile && (nav === "Contacts" || nav === "Me");
  const desktopContacts = !mobile && nav === "Contacts";
  const chatProfile = nav === "Chats";
  const profileVersion = (id: string) => JSON.stringify([directory.names[id], directory.remarks[id], directory.avatars[id],
    id === session?.user.id ? directory.own_handle : directory.contacts.find(person => person.id === id)?.handle]);
  const ownProfile = nav === "Settings" ? profiles.get(session.user.id + "/own") : undefined;
  const profilePage = profile && <ProfileView key={profile.id} user={profile} session={session}
    cache={profiles} directoryVersion={profileVersion(profile.id)}
    reconnecting={connection === "Reconnecting"}
    relationVersion={directory.contacts.some(person => person.id === profile.id) ? "contact"
      : directory.pending_contacts.find(request => request.user.id === profile.id)?.request_id ?? "other"}
    refresh={refresh} close={closeProfile} edited={profileEdited}
    message={() => create({ kind: "direct", contact_id: profile.id })} />;
  const viewSelection = privateSelection.current;
  const imageScope = useMemo(() => fullClient ? { cache: images, previewAccess,
    avatarExpires: avatarValidated + 24 * hour } : undefined, [images, previewAccess, avatarValidated]);
  return <ServerClockOffset.Provider value={clockOffset}><WorkspaceImages.Provider value={imageScope}>
    <People.Provider value={{ remarks: names, avatars: directory.avatars, online: connected, open: openProfile }}>
  <main onClickCapture={event => {
    const target = (event.target as Element).closest("button")?.getBoundingClientRect();
    profilePoint.current = event.detail ? { x: event.clientX, y: event.clientY }
      : { x: target?.right ?? 0, y: target?.top ?? 0 };
  }} className={"shell" + (conversationOpen ? " conversation-open" : "") + (profile ? " profile-open" : "")
    + (wideMobile ? " mobile-split" : "")}>
    <nav className="rail" aria-label={t("Main navigation", "主导航")}>
      <button className="rail-brand icon-button" aria-label={t("Your profile", "我的资料")} title={t("Your profile", "我的资料")}
        aria-haspopup={desktop ? "dialog" : undefined} aria-expanded={desktop ? quickProfile?.user.id === session.user.id : undefined}
        onClick={() => openProfile(session.user)}><PersonAvatar user={session.user} /></button>
      <div className="rail-links">{pages.map(({ name, Icon }) =>
        <button key={name} aria-label={tabLabel(name)} title={tabLabel(name)}
          aria-describedby={attention[name] ? `rail-status-${name}` : undefined}
          aria-current={nav === name ? "page" : undefined} onClick={() => navigate(name)}>
          <span className="rail-icon"><Icon size={24} fill={nav === name ? "currentColor" : "none"} />
            {attention[name] && <span className="rail-dot" aria-hidden="true" />}
          </span><span>{tabLabel(name)}</span>
        </button>)}</div>
      <button className="rail-settings icon-button" title={t("Settings", "设置")} aria-label={t("Settings", "设置")}
        aria-haspopup="dialog" data-open={settingsVisible}
        aria-description={settingsVisible ? t("Bring settings to the front", "将已打开的设置窗口置于前台") : undefined} onClick={() => navigate("Settings")}>
        <Settings size={23} fill={settingsVisible ? "currentColor" : "none"} />
      </button>
      <button className="rail-menu icon-button" ref={railMenu} title={t("Menu", "菜单")} aria-label={t("Menu", "菜单")} aria-haspopup="menu"
        aria-expanded={menuAnchor !== undefined && menuAnchor === railMenu.current}
        onClick={event => openMenu(event.currentTarget, [
          { label: t("About Zibblu", "关于 Zibblu"), icon: <Info size={17} />, action: () => setAbout(true) },
          { label: t("Switch account", "切换账号"), icon: <UsersRound size={17} />, divider: true, action: () => void switchAccount(), disabled: leaving },
          { label: t("Sign out", "退出登录"), icon: <LogOut size={17} />, danger: true, action: () => void signOut(), disabled: leaving },
        ])}><Menu size={23} /></button>
    </nav>
    {mobile && <nav className="phone-tabs" aria-label={t("Main navigation", "主导航")}>
      {[...pages, { name: "Me", Icon: UserRound } as const].map(({ name, Icon }) => {
        const selectedTab = name === nav || (name === "Me" && nav === "Settings");
        return <button key={name} aria-current={selectedTab ? "page" : undefined}
          aria-describedby={attention[name] ? `rail-status-${name}` : undefined} onClick={() => navigate(name)}>
          <span className="rail-icon"><Icon size={24} fill={selectedTab ? "currentColor" : "none"} />
            {attention[name] && <span className="rail-dot" aria-hidden="true" />}
          </span><span>{tabLabel(name)}</span>
        </button>;
      })}
    </nav>}
    <div className="sr-only" aria-live="polite" aria-atomic="true">
      {pages.map(({ name }) => <span key={name} id={`rail-status-${name}`}>{attention[name] && `${attention[name]}. `}</span>)}
    </div>
    <div className="shell-main">
      <header className={"topbar" + (desktop ? " windows-topbar" : "")}>
        <WindowDrag className="app-name">Zibblu</WindowDrag>
        <div className="chat-actions">
        {connected && desktop
          ? <span className="connection-quiet" role="status" aria-label={t("Connected", "已连接")} title={t("Connected", "已连接")}>
              <span className="connection-dot" />
            </span>
          : <div className={"connection " + (connected ? "connected" : "disconnected")} role="status">
              <span className="connection-dot" />{connection === "Connected" ? t("Connected", "已连接")
                : connection === "Reconnecting" ? t("Reconnecting", "重连中") : t("Connecting", "连接中")}
            </div>}
        </div>
        {windows && <WindowControls />}
      </header>
      {failure && <div className="top-toast top-toast-error" role="alert">
        <span>{failure}</span>
        <button className="icon-button" aria-label={t("Dismiss error", "关闭错误提示")} onClick={() => setFailure("")}><X size={15} /></button>
      </div>}
      {syncProblem && <div className="workspace-error" role="alert">{syncProblem}</div>}
      {visibleFailure !== undefined && <div key={visibleFailure} className="send-failure-toast" role="alert">
        {t("A message from deleted history could not be sent.", "已删除聊天记录中的一条消息发送失败。")}
      </div>}
      {viewerSentNotice && <div className="viewer-sent-toast" role="status">
        {forwardNotice(viewerSentNotice)}
      </div>}
      {toast && !failure && <div key={toast.id} className={"top-toast" + (toast.tone === "error" ? " top-toast-error" : "")}
        role={toast.tone === "error" ? "alert" : "status"}>
        <span>{toast.text}</span>
      </div>}
      {mobile && !connected && <div className="mobile-connection" role="status">{connection === "Reconnecting" ? t("Reconnecting", "重连中") : t("Connecting", "连接中")}</div>}
      <div className={"workspace-content" + (splitProfile ? " mobile-profile-layout" : "")
        + (desktopContacts ? " contacts-layout" : "")
        + (desktopContacts && (directoryContact || selectedAssistant) && selectedContact?.narrowDetail ? " contact-detail-open" : "")
        + (profile && !splitProfile && !chatProfile && !desktopContacts ? " profile-replaces-root" : "")}>
      {nav === "Chats" && <div className={"chat-layout" + (conversationOpen ? " mobile-chat-open" : "")
        + (profile && chatProfile ? " chat-profile-open" : "")}>
        <ChatList chats={assistantChat ? [...directory.conversations, assistantChat] : directory.conversations} drafts={drafts} own={session.user} selected={privateOpen && !pairedPrivate ? undefined : selected}
          open={selectChat} newChat={() => setNewChat(true)} addContact={() => setNewContact(true)}
          pickContact={directory.contacts.length ? () => navigate("Contacts") : undefined}
          rooms={privateRooms} activePrivate={privateId}
          openPrivate={selectPrivate} createQr={() => void createPrivateCode()}
          scan={() => setScanning(true)} openNearby={() => setNearby(true)}
          onPin={(id, pinned) => void api.setConversationPinned(id, pinned).then(() => refreshLocal()).catch(error => setFailure(errorMessage(error)))}
          onToggleRead={(id, unread) => void (unread ? api.setConversationManualUnread(id, true) : api.markConversationReadLocal(id)).then(() => refreshLocal()).catch(error => setFailure(errorMessage(error)))}
          onMute={(id, muted) => void api.setConversationMuted(id, muted).then(() => refreshLocal()).catch(error => setFailure(errorMessage(error)))}
          onPopout={id => void api.openChatWindow(id).catch(error => setFailure(errorMessage(error)))}
          onHide={id => void api.hideConversation(id).then(() => {
            setSelected(current => current === id ? undefined : current);
            setChatPage(current => current?.id === id ? undefined : current);
            setMobileChat(false);
            return refreshLocal();
          }).catch(error => setFailure(errorMessage(error)))}
          onDelete={chat => { setDeleteError(""); setDeletingChat(chat); }} />
        {privateId ? <PrivateChatView key={privateId} id={privateId} own={session.user}
            isContact={id => directory.contacts.some(person => person.id === id)}
            draft={drafts["private/" + privateId]?.text ?? ""}
            setDraft={change => setDraft("private/" + privateId, previous => ({ text: change(previous.text) }))}
            back={backFromChat} showCode={showPrivateCode} onClosed={invalidated => privateClosed(privateId, viewSelection, invalidated)}
            switchMode={pairedPrivate && !exclusiveRoom ? returnToNormal : undefined} />
          : builtinActive ? <BuiltinAssistant key={session.server + "/" + session.user.id} server={session.server} own={session.user} hidden={hidden} recalled={recalled} assistants={assistants} chats={directory.conversations}
            {...aiHistory.history}
            settings={() => navigate("Settings", true)} refresh={refresh} back={() => setMobileChat(false)} />
          : active ? <ChatView key={active.id + ":" + (active.joined_after ?? "")} chat={active}
            own={session.user} server={session.server} revision={revision} profileOpen={!!profile} historyCache={historyCache}
            privateRoom={availablePrivate}
            paneVisible={mobileChat || (mobile ? wideMobile : !narrowChat)}
            requested={chatPage?.id === active.id ? chatPage : undefined}
            sourceFocus={sourceFocus?.conversation === active.id ? sourceFocus : undefined}
            latestAiSeq={latestAiSeq} recalled={recalled}
            hidden={hidden} hide={seq => hide(active.id, seq)} removeHistory={entire => removeHistory(active.id, entire)} readReceipts={directory.read_receipts && connected && !profile && !quickProfile}
            draft={drafts[active.id] ?? { text: "" }} setDraft={change => setDraft(active.id, change)}
            sending={sendingChats.has(active.id)} beginSending={() => beginSending(active.id)} endSending={() => endSending(active.id)}
            transfers={transfers} changed={changed} refresh={refresh} back={() => setMobileChat(false)}
            pasteFiles={() => pasteFiles(active.id)}
            pickAttachments={kind => pickAttachments(active.id, kind)} openPrivate={() => void invitePrivate(active)}
            aiChat={{
              assistants, settings: () => navigate("Settings", true),
              loadingAssistants: aiDirectory.loading,
              retryAssistants: aiDirectory.failure ? aiDirectory.retry : undefined,
              ...aiHistory.history,
              cancelJob: id => void ai.cancelJob(id).catch(error => setFailure(errorMessage(error))),
              dismissJob: id => void ai.dismissJob(id).catch(error => setFailure(errorMessage(error))),
              dismiss: id => void ai.dismissReply(id).catch(error => setFailure(errorMessage(error))),
            }} />
          : <section className="chat-blank">
            {directory.conversations.length || assistantChat || privateRooms.length
              ? <Blank icon={<MessageCircle size={28} />} title={t("Select a chat", "选择会话")} />
              : <Brand />}
          </section>}
        {chatProfile && profilePage}
      </div>}
      {(desktop || nav === "Contacts") && <Contacts active={nav === "Contacts"} details={openDetails} directory={directory} own={session.user.id}
        selected={desktop ? selectedContact?.id : profile?.id} refresh={refresh} create={create} reopenGroup={reopenHiddenGroup}
        openAvatar={openContactCard} addContact={() => setNewContact(true)}
        assistant={assistantContact} openAssistant={() => selectChat(builtinAssistantId)} />}
      {nav === "Files" && <FilesView revision={revision} recalled={recalled} hidden={hidden} transfers={transfers} onChanged={changed} />}
      {nav === "Me" && <section className="settings-page phone-me">
        <header className="workspace-heading"><h1>{tabLabel("Me")}</h1></header>
        <button className="phone-profile drawer-action" onClick={() => openProfile(session.user)}>
          <PersonAvatar user={session.user} large />
          <span><strong>{displayName(session.user, names)}</strong>
            {displayName(session.user, names) !== session.user.handle && <small className="muted">@{session.user.handle}</small>}</span><ChevronRight size={20} />
        </button>
        <div className="phone-me-actions">
          <button className="drawer-action" onClick={() => navigate("Settings")}><Settings size={19} />{t("Settings", "设置")}{" "}<ChevronRight size={17} /></button>
          <button className="drawer-action" onClick={() => setAbout(true)}><Info size={19} />{t("About Zibblu", "关于 Zibblu")}{" "}<ChevronRight size={17} /></button>
        </div>
        <button className="drawer-action danger" disabled={leaving} onClick={() => void signOut()}><LogOut size={19} />{t("Sign out", "退出登录")}</button>
      </section>}
      {nav === "Settings" && <SettingsView {...{ session, privateQuiet, setPrivateQuiet, closeAction, setCloseAction, language, setLanguage }}
        cover={ownProfile?.profile.cover ? { version: ownProfile.profile.cover, expires_at: ownProfile.expires_at } : undefined}
        back={mobile ? () => navigate("Me") : undefined} openAssistants={openAssistants} notify={notify}
        readReceipts={directory.read_receipts} setReadReceipts={async enabled => {
          await api.setReadReceipts(enabled);
          await refreshInFlight.current;
          setDirectory(previous => ({ ...previous, read_receipts: enabled }));
          await refresh();
        }}
        storageSettings={<StorageSettings
          ownId={session.user.id}
          conversations={allConversations.length ? allConversations : directory.conversations}
          remarks={names}
          avatars={directory.avatars}
          revision={revision}
          loadStats={api.storageStats}
          clearAiPromptItems={api.clearAiPromptItems}
          clearCache={async () => {
            const report = await api.clearCache();
            void refreshLocal();
            return report;
          }}
        />}
        assistantSettings={<AssistantSettings owner={session.user.id} server={session.server} {...aiDirectory} onNotice={notify} />} />}
      {!chatProfile && profilePage}
      {desktop && directoryContact && <ProfileView key={directoryContact.id} active={desktopContacts}
        cache={profiles} directoryVersion={profileVersion(directoryContact.id)}
        user={directoryContact} session={session} relationVersion="contact" reconnecting={connection === "Reconnecting"}
        close={() => closeContactDetails(directoryContact.id)} refresh={refresh} edited={profileEdited}
        onContactUnavailable={invalidateContact} message={() => create({ kind: "direct", contact_id: directoryContact.id })} />}
      {desktopContacts && selectedAssistant && <AssistantContact id={builtinAssistantId}
        name={builtinAssistantName(assistantRemark)} remark={assistantRemark} save={setAssistantRemark}
        close={() => closeContactDetails(builtinAssistantId)} message={() => selectChat(builtinAssistantId)} />}
      {desktopContacts && desktop && !directoryContact && !selectedAssistant && <section className="chat-blank contact-detail-empty">
        {directory.contacts.length || assistantAvailable
          ? <Blank icon={<UserRound size={28} />} title={t("Select a contact", "选择联系人")} />
          : <Blank icon={<UserRound size={28} />} title={t("No contacts yet", "暂无联系人")}>
            <button className="button primary" onClick={() => setNewContact(true)}>{t("Add friend", "添加朋友")}</button>
          </Blank>}
      </section>}
      {(splitProfile || (desktopContacts && !desktop)) && !profile && <section className="chat-blank">
        <Blank icon={<UserRound size={28} />} title={nav === "Me" ? t("Personal information", "个人信息") : t("Select a contact", "选择联系人")} />
      </section>}
      </div>
    </div>
    {quickProfile && (!quickProfile.fromContacts || quickContact)
      && <ProfileView key={quickProfile.user.id} popup point={quickProfile.point} user={quickContact ?? quickProfile.user} session={session}
      cache={profiles} directoryVersion={profileVersion(quickProfile.user.id)}
      relationVersion={quickContact ? "contact"
        : directory.pending_contacts.find(request => request.user.id === quickProfile.user.id)?.request_id ?? "other"}
      reconnecting={connection === "Reconnecting"} refresh={refresh} close={() => setQuickProfile(undefined)}
      edited={profileEdited} onContactUnavailable={quickProfile.fromContacts ? invalidateContact : undefined} />}
    {about && <About close={() => setAbout(false)} />}
    {privateTargets && <PrivateTargets people={privateTargets.members.filter(user => user.id !== session.user.id)}
      close={() => setPrivateTargets(undefined)} start={invited => startPrivate(privateTargets, invited)} />}
    {nearby && <NearbyDevices own={session.user.id} close={() => setNearby(false)} invited={id => {
      setNearby(false);
      void api.privateRooms().then(({ rooms }) => {
        showPrivate(id, rooms.find(room => room.id === id)?.conversation);
      }).catch(() => showPrivate(id));
    }} />}
    {shareCode && <ShareQr code={shareCode} server={session.server} close={() => setShareCode(undefined)} />}
    {scanning && <ScanQr session={session} close={() => setScanning(false)}
      contactFound={user => { setScanning(false); openProfile(user); }}
      groupJoined={id => { setScanning(false); selectChat(id); void refresh(); }}
      privateJoined={id => { setScanning(false); selectPrivate(id); }} />}
    {newChat && <NewChat contacts={directory.contacts} create={create} close={() => setNewChat(false)} findPeople={() => {
      setNewChat(false); navigate("Contacts"); setNewContact(true);
    }} />}
    {newContact && <AddContact session={session} directory={directory} refresh={refresh} close={() => setNewContact(false)} />}
    {deletingChat && <Dialog title={t("Delete chat", "删除聊天")} close={() => setDeletingChat(undefined)} closeDisabled={deleteBusy}>
      <p>{deletingChat.id === builtinAssistantId ? t("Clear assistant history on this device?", "清除本机的助手聊天记录？") : <>
        {t(`Delete chat history and drafts for “${chatName(deletingChat, session.user.id, names)}” on this device? `,
          `删除本机「${chatName(deletingChat, session.user.id, names)}」的聊天记录和草稿？`)}
        {deletingChat.title ? t("You’ll stay in the group. ", "不会退出群聊。") : t("You’ll keep this contact. ", "联系人会保留。")}
        {t("Pending messages and files will still be sent.", "待发的消息和文件会继续发送。")}
      </>}</p>
      {deleteError && <p className="inline-error" role="alert">{deleteError}</p>}
      <div className="dialog-actions">
        <button type="button" className="button subtle" disabled={deleteBusy} onClick={() => setDeletingChat(undefined)}>
          {t("Cancel", "取消")}
        </button>
        <button type="button" className="button danger" disabled={deleteBusy || sendingChats.has(deletingChat.id)} onClick={async () => {
          setDeleteBusy(true);
          setDeleteError("");
          try {
            await removeHistory(deletingChat.id, true);
            setDeletingChat(undefined);
          } catch (error) {
            setDeleteError(errorMessage(error));
          } finally {
            setDeleteBusy(false);
          }
        }}>{t("Delete", "删除")}</button>
      </div>
    </Dialog>}
    {invitation && <PrivateInvitationOverlay key={invitation.id} room={invitation} />}
  </main></People.Provider></WorkspaceImages.Provider></ServerClockOffset.Provider>;
}

function mergeDirectory(previous: Directory, next: Directory): Directory {
  const keep = <T,>(old: T, value: T) => JSON.stringify(old) === JSON.stringify(value) ? old : value;
  const contacts = keep(previous.contacts, next.contacts);
  const conversations = keep(previous.conversations, next.conversations);
  const pending_contacts = keep(previous.pending_contacts, next.pending_contacts);
  const remarks = keep(previous.remarks, next.remarks);
  const names = keep(previous.names, next.names);
  const avatars = keep(previous.avatars, next.avatars);
  return next.own_handle === previous.own_handle && contacts === previous.contacts && conversations === previous.conversations
    && pending_contacts === previous.pending_contacts && remarks === previous.remarks
    && names === previous.names && avatars === previous.avatars && next.read_receipts === previous.read_receipts
    ? previous : { ...next, contacts, conversations, pending_contacts, remarks, names, avatars };
}

function About({ close }: { close?: () => void }) {
  const [terms, setTerms] = useState(false);
  const [version, setVersion] = useState("");
  useEffect(() => { void getVersion().then(setVersion).catch(() => {}); }, []);
  const content = <>
    <div className="about-app"><Brand /><div><strong>Zibblu {version}</strong><p className="muted">{t("Chat freely. Share privately.", "畅快聊天，私下分享。")}</p></div></div>
    <div className="about-links"><button type="button" className="text-button" onClick={() => setTerms(true)}>{aiTermsLabel()}</button></div>
  </>;
  const dialog = terms && <AiTermsDialog close={() => setTerms(false)} />;
  if (!close) return <section className="settings-group">{content}{dialog}</section>;
  return dialog || <Dialog title={t("About Zibblu", "关于 Zibblu")} close={close}>{content}</Dialog>;
}


function Contacts({ active, directory, own, selected, refresh, create, reopenGroup, addContact, details, openAvatar, assistant, openAssistant }: {
  active: boolean; openAvatar: (user: User) => void; own: string;
  details: (user: User) => void;
  directory: Directory; selected?: string; refresh: () => Promise<void>; create: (request: ConversationRequest) => Promise<void>;
  reopenGroup: (id: string) => Promise<void>;
  addContact: () => void;
  assistant?: User; openAssistant: () => void;
}) {
  const { contacts, pending_contacts } = directory;
  const { remarks, open } = useContext(People);
  const menu = useRowMenu();
  const [search, setSearch] = useState("");
  const list = useRef<HTMLDivElement>(null);
  const scrollTop = useRef(0);
  const [failure, setFailure] = useState("");
  const [busy, setBusy] = useState(false);
  const [hiddenGroups, setHiddenGroups] = useState<Conversation[]>([]);

  useEffect(() => {
    if (!active) return;
    let current = true;
    void api.hiddenGroupConversations()
      .then(groups => { if (current) setHiddenGroups(groups); })
      .catch(() => { if (current) setHiddenGroups([]); });
    return () => { current = false; };
  }, [active, directory]);

  useLayoutEffect(() => {
    if (desktop && active && list.current) list.current.scrollTop = scrollTop.current;
  }, [active]);

  async function perform(action: () => Promise<unknown>) {
    if (busy) return;
    setBusy(true);
    setFailure("");
    try { await action(); }
    catch (error) { setFailure(errorMessage(error)); }
    finally { setBusy(false); }
  }

  const windowsContacts = useMemo(() => active && desktop ? orderContacts(assistant ? [...contacts, assistant] : contacts, remarks) : [],
    [active, contacts, remarks, assistant]);
  if (!active) return null;
  const query = search.trim().toLocaleLowerCase();
  const matches = (name: string) => name.toLocaleLowerCase().includes(query);
  const filtered = (desktop ? windowsContacts : contacts.map(user => ({
    user, name: displayName(user, remarks), letter: "", showHandle: false,
  })))
    .filter(({ user, name }) => matches(user.handle) || matches(name));
  if (!desktop) filtered.sort((a, b) => a.name.localeCompare(b.name, appLanguage()));
  const requests = pending_contacts.filter(({ user }) => matches(user.handle) || matches(displayName(user, remarks)));
  const groups = new Map<string, typeof filtered>();
  for (const entry of filtered) {
    const group = groups.get(entry.letter);
    if (group) group.push(entry);
    else groups.set(entry.letter, [entry]);
  }
  const emptyText = query ? t("No matching contacts", "没有匹配的联系人") : t("No contacts yet", "暂无联系人");
  const matchingHiddenGroups = hiddenGroups
    .map(chat => ({ chat, name: chatName(chat, own, remarks) }))
    .filter(({ name }) => !query || matches(name));
  return <section className="settings-page contacts-screen">
    {mobile && <header className="workspace-heading"><h1>{tabLabel("Contacts")}</h1></header>}
    <form className="chat-list-head" role={desktop ? "search" : undefined} onSubmit={event => {
      event.preventDefault();
      if (!query || matchingHiddenGroups.length || requests.length) return;
      if (filtered.length === 1) details(filtered[0].user);
    }}>
      <WorkspaceSearchField label={t("Search contacts", "搜索联系人")} otherIconSize={17}
        value={search} onChange={event => {
          if (desktop) {
            scrollTop.current = 0;
            if (list.current) list.current.scrollTop = 0;
          }
          setSearch(event.currentTarget.value);
        }} />
      <button type="button" className="icon-button new-conversation" title={t("Add contact", "添加联系人")}
        aria-label={t("Add contact", "添加联系人")} aria-haspopup={desktop ? "dialog" : undefined}
        onClick={addContact}><UserRoundPlus size={desktop ? 20 : 21} /></button>
    </form>
    <div className="contacts-list" ref={list}
      onScroll={desktop ? event => { scrollTop.current = event.currentTarget.scrollTop; } : undefined}>
    {failure && <p className="inline-error" role="alert">{failure}</p>}
    {matchingHiddenGroups.length > 0 && <section>
      <h2 className="section-title">{t("Hidden group chats", "已隐藏的群聊")}</h2>
      <div className="contact-requests">
        {matchingHiddenGroups.map(({ chat, name }) => <div className="contact-row" key={chat.id}>
          <button type="button" className="person-link contact-name" disabled={busy}
            onClick={() => void perform(() => reopenGroup(chat.id))}>
            <GroupAvatar chat={chat} />
            <span><strong>{name}</strong></span>
            {mobile && <ChevronRight size={20} aria-hidden />}
          </button>
        </div>)}
      </div>
    </section>}
    {requests.length > 0 && <section>
      <h2 className="section-title">{t("Contact requests", "新的朋友")}</h2>
      <div className="contact-requests">
        {requests.map(({ user, incoming, greeting, request_id }) => <div className="contact-row" key={user.id}>
          <button className="person-link contact-name" aria-current={selected === user.id || undefined} onClick={() => open?.(user)}>
            <PersonAvatar user={user} /><span><strong>{displayName(user, remarks)}</strong>
              <small>{incoming ? t("Wants to connect", "请求添加你为联系人") : t("Waiting for approval", "等待通过")}</small>
              {greeting && <span className="contact-greeting">{greeting}</span>}
            </span>
          </button>
          {incoming ? <>
            <button className="button subtle" disabled={busy} onClick={() => void perform(async () => {
              await api.respondContact(user.id, false, request_id); await refresh();
            })}>{t("Decline", "拒绝")}</button>
            <button className="button primary" disabled={busy} onClick={() => void perform(async () => {
              await api.respondContact(user.id, true, request_id); await refresh();
            })}>{t("Approve", "通过")}</button>
          </> : <button className="button subtle" disabled={busy} onClick={() => void perform(async () => {
            await api.removeContact(user.id); await refresh();
          })}>{t("Cancel request", "取消申请")}</button>}
        </div>)}
      </div>
    </section>}
    {filtered.length ? <div className="contacts" aria-label={tabLabel("Contacts")}>
      {[...groups].map(([letter, entries]) => <div className={letter ? "contact-group" : undefined} key={letter}>
        {letter && <h2 className="contact-group-letter">{letter}</h2>}
        {entries.map(({ user, name, showHandle }) => {
          const builtin = user.id === builtinAssistantId;
          const avatar = builtin ? <Brand avatar />
            : <PersonAvatar user={user} />;
          const message = builtin ? openAssistant : () => void perform(() => create({ kind: "direct", contact_id: user.id }));
          return <div className="contact-row" key={user.id}>
            {desktop && !builtin && <button className="contact-avatar icon-button" type="button" aria-haspopup="dialog"
              onClick={() => openAvatar(user)}
              aria-label={t("View profile", "查看资料") + " " + name}>{avatar}</button>}
            <button className="person-link contact-name" aria-current={selected === user.id || undefined}
              data-contact-id={desktop ? user.id : undefined} onClick={() => details(user)}
              {...menu([
                { label: t("View profile", "查看资料"), icon: <UserRound size={17} />, action: () => details(user) },
                { label: t("Message", "发消息"), icon: <MessageSquare size={17} />, action: message },
              ])}>
              {(!desktop || builtin) && avatar}
              {showHandle ? <span className="contact-identity"><strong>{name}</strong><small>{builtin ? "" : "@"}{user.handle}</small></span> : <strong>{name}</strong>}
              {mobile && <ChevronRight size={20} aria-hidden />}
            </button>
          </div>;
        })}
      </div>)}
    </div> : matchingHiddenGroups.length === 0 && !requests.length ? <p className="list-empty muted" role={desktop ? "status" : undefined}>{desktop ? emptyText
      : query ? t("No matching contacts.", "没有匹配的联系人。") : t("No contacts yet.", "暂无联系人。")}</p> : null}
    </div>
  </section>;
}

function NewChat({ contacts, create, close, findPeople }: {
  contacts: User[]; create: (request: ConversationRequest) => Promise<void>; close: () => void; findPeople: () => void;
}) {
  const { remarks } = useContext(People);
  const [group, setGroup] = useState(true);
  const [title, setTitle] = useState("");
  const [members, setMembers] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState("");

  async function start(request: ConversationRequest) {
    if (busy) return;
    setBusy(true);
    setFailure("");
    try { await create(request); }
    catch (error) { setFailure(errorMessage(error)); }
    finally { setBusy(false); }
  }

  function submit(event: FormEvent) {
    event.preventDefault();
    void start({ kind: "group", title, contact_ids: members });
  }

  return <Dialog className="new-conversation-dialog" title={t("New conversation", "新建会话")} mobilePage closeDisabled={busy} close={close}>
    {contacts.length === 0 ? <div className="dialog-empty">
      <p>{t("No contacts yet.", "暂无联系人。")}</p>
      <button className="button primary" onClick={findPeople}>{t("Find contacts", "查找联系人")}{" "}<ArrowRight size={16} /></button>
    </div> : <>
      <SegmentedControl
        label={t("Conversation type", "会话类型")}
        value={group ? "group" : "direct"}
        disabled={busy}
        onChange={next => { setGroup(next === "group"); setFailure(""); }}
        options={[
          { value: "direct", label: t("Direct message", "单聊") },
          { value: "group", label: t("Group", "群聊") },
        ]}
      />
      {group ? <form className="group-form" onSubmit={submit}>
        <FloatingField label={t("Group name", "群聊名称")} required maxLength={64} value={title} onChange={event => setTitle(event.target.value)} />
        <fieldset className="dialog-contacts"><legend>{t("Choose 2–15 contacts", "选择 2 至 15 位联系人")}</legend>{contacts.map(user => {
          const checked = members.includes(user.id);
          return <Choice key={user.id} checked={checked} disabled={busy || (!checked && members.length >= 15)}
            onChange={() => setMembers(current => checked ? current.filter(id => id !== user.id) : [...current, user.id])}>
            <PersonAvatar user={user} /><span>{displayName(user, remarks)}</span>
          </Choice>;
        })}</fieldset>
        {failure && <p className="inline-error" role="alert">{failure}</p>}
        <button className="button primary" type="submit" disabled={busy || members.length < 2 || !title.trim()}>{t("Create group", "创建群聊")}</button>
      </form> : <>
        <div className="dialog-contacts">{contacts.map(user => <button className="pick-contact" key={user.id} disabled={busy}
          onClick={() => void start({ kind: "direct", contact_id: user.id })}><PersonAvatar user={user} /> {displayName(user, remarks)}<ArrowRight size={16} /></button>)}</div>
        {failure && <p className="inline-error" role="alert">{failure}</p>}
      </>}
    </>}
  </Dialog>;
}

const narrowWindow = window.matchMedia("(max-width: 740px)");
function subscribeWindowWidth(update: () => void) {
  narrowWindow.addEventListener("change", update);
  return () => narrowWindow.removeEventListener("change", update);
}

export function SettingsView({ standalone = false, session, cover, privateQuiet, setPrivateQuiet, readReceipts, setReadReceipts, closeAction, setCloseAction, language, setLanguage, storageSettings, assistantSettings, back, openAssistants, notify }: {
  standalone?: boolean;
  session: Session;
  cover?: SettingsCover | null;
  closeAction?: CloseAction; setCloseAction: (action: CloseAction) => Promise<void>;
  language: AppLanguage; setLanguage: (language: AppLanguage) => Promise<void>;
  privateQuiet: boolean; setPrivateQuiet: (quiet: boolean) => Promise<void>;
  readReceipts: boolean; setReadReceipts: (enabled: boolean) => Promise<void>;
  storageSettings: ReactNode;
  assistantSettings: ReactNode;
  back?: () => void;
  openAssistants: boolean;
  notify: (text: string, tone?: "status" | "error") => void;
}) {
  const { remarks } = useContext(People);
  const account = { id: "account", label: t("Account & devices", "账号与设备"), Icon: CircleUserRound } as const;
  const general = { id: "general", label: t("General", "通用"), Icon: Settings } as const;
  const sections = [
    general, account,
    { id: "chat_privacy", label: t("Chat & privacy", "聊天与隐私"), Icon: MessageCircle },
    { id: "storage", label: t("Storage", "存储空间"), Icon: HardDrive },
    { id: "assistants", label: t("AI assistants", "AI 助理"), Icon: Bot },
    { id: "about", label: t("About", "关于"), Icon: Info },
  ] as const;
  type Section = typeof sections[number]["id"];
  type Operation = "preferences" | "retire" | "account";
  const split = useMobileSplit();
  const narrow = useSyncExternalStore(subscribeWindowWidth, () => narrowWindow.matches);
  const compact = mobile ? !split : narrow && !standalone;
  const [section, setSection] = useState<Section>(openAssistants ? "assistants" : sections[0].id);
  const [nested, setNested] = useState(openAssistants);
  useEffect(() => {
    if (!desktop) return;
    const switchSection = listen("zibblu-focus-assistants", () => {
      if (pendingRef.current) return;
      setRetiring(undefined);
      setFailure(undefined);
      setSection("assistants");
      setNested(true);
    });
    return () => { void switchSection.then(stop => stop()); };
  }, []);
  const detailOpen = !compact || nested;
  const [pending, setPending] = useState<Operation>();
  const pendingRef = useRef<Operation>(undefined);
  const showSaving = useDelayedStatus(pending === "preferences");
  const [failure, setFailure] = useState<{ operation: Operation; message: string; retry: () => void }>();
  const [deviceList, setDeviceList] = useState<Device[]>();
  const [retiring, setRetiring] = useState<Device>();
  const [loadingDevices, setLoadingDevices] = useState(false);
  const [deviceError, setDeviceError] = useState("");
  const [deviceRefresh, setDeviceRefresh] = useState(0);
  const deviceRow = useRef<HTMLElement | null>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const currentSection = useRef<HTMLButtonElement>(null);
  const focusAfterNavigation = useRef(false);
  useLayoutEffect(() => {
    if (!focusAfterNavigation.current) return;
    focusAfterNavigation.current = false;
    if (detailOpen) heading.current?.focus();
    else currentSection.current?.focus();
  }, [detailOpen, section]);

  const run = useCallback(async (operation: Operation, change: () => Promise<void>, doneNotice?: string) => {
    if (pendingRef.current) return;
    pendingRef.current = operation;
    const started = performance.now();
    setPending(operation);
    setFailure(undefined);
    try {
      await change();
      if (doneNotice && (operation !== "preferences" || performance.now() - started >= STATUS_DELAY_MS)) notify(doneNotice);
    } catch (error) {
      setFailure({ operation, message: errorMessage(error), retry: () => void run(operation, change, doneNotice) });
    } finally {
      pendingRef.current = undefined;
      setPending(undefined);
    }
  }, [notify]);

  // Looking up other devices must never lock the rest of Settings. Discard
  // late reads when navigating away, including a response from an older visit.
  useEffect(() => {
    if (section !== "account" || !detailOpen) return;
    let active = true;
    setDeviceError("");
    setLoadingDevices(true);
    void api.devices().then(items => {
      if (active) setDeviceList(items);
    }).catch(error => {
      if (active) setDeviceError(errorMessage(error));
    }).finally(() => { if (active) setLoadingDevices(false); });
    return () => { active = false; };
  }, [section, detailOpen, deviceRefresh]);

  function cancelRetire() {
    if (pending) return;
    setRetiring(undefined);
    setFailure(undefined);
    const row = deviceRow.current;
    requestAnimationFrame(() => row?.querySelector<HTMLButtonElement>(".device-remove")?.focus());
  }

  function goBack() {
    if (pending) return;
    if (retiring) { cancelRetire(); return; }
    if (compact && detailOpen) {
      focusAfterNavigation.current = true;
      setNested(false);
    } else back?.();
  }
  useMobileBack(back ? goBack : undefined, 5);
  const sectionLabel = sections.find(item => item.id === section)?.label;
  const settingTitle = t("Settings", "设置");
  const retryError = (operation: Operation) => failure?.operation === operation && <div className="settings-feedback">
    <p className="inline-error" role="alert">{failure.message}</p>
    <button className="button subtle small" type="button" onClick={failure.retry}>{actions.retry}</button>
  </div>;
  return <section className={"settings-page settings-screen" + (compact ? " settings-compact" : "")}
    onKeyDown={event => {
      if (event.key !== "Escape" || event.defaultPrevented || event.nativeEvent.isComposing || !retiring
        || (event.target as Element).closest("dialog")) return;
      event.preventDefault();
      cancelRetire();
    }}>
    <header className="workspace-heading settings-heading">
      {(back || (compact && detailOpen)) && <button className="icon-button settings-back" aria-label={actions.back} onClick={goBack}
        aria-disabled={!!pending}><ChevronLeft size={24} /></button>}
      <h1 ref={heading} tabIndex={-1}>{compact && detailOpen ? sectionLabel : settingTitle}</h1>
    </header>
    <nav className="settings-nav" hidden={compact && detailOpen} aria-label={settingTitle}>
      {sections.map(({ id, label, Icon }) => <button key={id} className="drawer-action" type="button" title={standalone ? label : undefined}
        ref={id === section ? currentSection : undefined}
        aria-current={id === section && detailOpen ? "page" : undefined} aria-disabled={!!pending} onClick={() => {
          if (pending) return;
          focusAfterNavigation.current = compact && !detailOpen;
          setRetiring(undefined);
          setFailure(undefined);
          setSection(id);
          setNested(true);
        }}>
        <Icon size={20} /><span>{label}</span>{compact && <ChevronRight size={16} />}
      </button>)}
    </nav>
    <div className="settings-detail" key={section} data-section={section} hidden={!detailOpen}>
      {!compact && <h2 className="settings-page-title">{sectionLabel}</h2>}
      {section === "account" && <>
        <section className="settings-group">
          <div className="settings-identity">
            <SettingsProfileCover id={session.user.id} cover={cover} />
            <PersonAvatar user={session.user} large />
            <div className="identity-text">
              <strong dir="auto">{displayName(session.user, remarks)}</strong>
              {displayName(session.user, remarks) !== session.user.handle && <span dir="auto">@{session.user.handle}</span>}
              <bdi dir="ltr">{session.server}</bdi>
            </div>
          </div>
          {hasCatalog(session.server) ? <div className="settings-account-center">
            <p>{t("You can only edit your openUrain account profile on the website. Use the sign-in page to change or recover your password.",
              "openUrain 账号资料只能在官网修改。管理或找回密码请前往官网登录页。")}</p>
            <p>{t("Edit your Zibblu chat name, avatar and public ID separately in Your profile.",
              "聊天昵称、头像和公开 ID 可在 Zibblu「我的资料」中单独编辑。")}</p>
            <button type="button" className="button subtle" disabled={!!pending} onClick={() => void run("account", api.openAccountCenter)}>
              {t("Open account center", "前往官网账号中心")} <ExternalLink size={15} aria-hidden="true" />
            </button>
            {retryError("account")}
          </div> : <RecoveryEmailSettings />}
        </section>
        <section className="settings-group">
          <div className="settings-group-head">
            <h2>{t("Active devices", "活跃设备")}</h2>
            <button className="icon-button settings-refresh" type="button" aria-label={deviceError ? actions.retry : t("Refresh devices", "刷新设备列表")}
              title={deviceError ? actions.retry : t("Refresh devices", "刷新设备列表")} disabled={!!pending || loadingDevices || !!retiring} onClick={() => setDeviceRefresh(n => n + 1)}>
              <RefreshCw size={15} />
            </button>
          </div>
          {loadingDevices && !deviceList && <p className="settings-row muted" role="status">{t("Loading devices…", "正在加载设备…")}</p>}
          {deviceList?.map(device => <div className="settings-row settings-device-row" key={device.id}>
            <span className="device-symbol">{device.current && desktop ? <Monitor size={19} /> : <Devices size={20} />}</span>
            <div className="settings-device-info">
              <strong>{device.current ? t("This device", "此设备") : t("Other device", "其他设备")}</strong>
              <small>{t("Last active ", "最近活跃 ")}<ChatTime value={device.last_seen_at} />
                {!device.current && " · " + device.id.slice(0, 6)}
              </small>
              {failure?.operation === "retire" && retiring?.id === device.id
                && <small role="alert" className="inline-error">{failure.message}</small>}
            </div>
            {!device.current && (retiring?.id === device.id ? <div className="settings-device-confirm">
                <button className="button subtle small" type="button" disabled={!!pending}
                  autoFocus onClick={cancelRetire}>{actions.cancel}</button>
                <button className="button danger small" type="button" disabled={!!pending}
                  onClick={() => void run("retire", async () => {
                    await api.retireDevice(device.id);
                    setDeviceList(current => current?.filter(item => item.id !== device.id));
                    setRetiring(undefined);
                  }, t("Device removed", "已移除设备"))}>{t("Remove", "确认移除")}</button>
              </div>
              : <button className="icon-button device-remove" type="button" disabled={!!pending || loadingDevices}
                aria-label={t("Remove device", "移除设备") + " " + device.id.slice(0, 6)}
                title={t("Remove device", "移除设备")}
                onClick={event => {
                  deviceRow.current = event.currentTarget.parentElement;
                  setRetiring(device);
                  setFailure(undefined);
                }}><X size={17} /></button>)}
          </div>)}
          {deviceError && <p className="inline-error" role="alert">{deviceError}</p>}
        </section>
      </>}
      {section === "general" && <section className="settings-group general-preferences">
        <div className="settings-language">
          <h3>{t("App language", "应用语言")}</h3>
          <SegmentedControl<AppLanguage> label={t("App language", "应用语言")} value={language}
            disabled={!!pending} onChange={next => void run("preferences", () => setLanguage(next), savedLabel(next))}
            options={[
              { value: "zh-CN", label: <span lang="zh-CN">简体中文</span> },
              { value: "en", label: <span lang="en">English</span> },
            ]} />
        </div>
        {windows && <CloseActionChoices showDefault action={closeAction} choose={action =>
          void run("preferences", () => setCloseAction(action), actions.saved)} disabled={!!pending} />}
      </section>}
      {section === "chat_privacy" && <section className="settings-group privacy-preferences">
        <label className="choice setting-switch settings-row">
          <PrivacyScene />
          <span className="privacy-text">{t("Read receipts", "消息回执")}
            <small>{t("Show delivery and read status in direct chats when both people opt in.", "双方开启后，单聊显示送达与已读状态。")}</small>
          </span>
          <input type="checkbox" role="switch" checked={readReceipts} aria-disabled={!!pending}
            onChange={event => { const enabled = event.target.checked; void run("preferences", () => setReadReceipts(enabled), actions.saved); }} />
          <span className="switch-track" aria-hidden="true" />
        </label>
        <label className="choice setting-switch settings-row">
          <PrivacyScene quiet />
          <span className="privacy-text">{t("Hide private invite pop-ups", "暂停私密聊天邀请弹窗")}
            <small>{t("Invitations still appear in Private chats.", "邀请仍保留在私密聊天中。")}</small>
          </span>
          <input type="checkbox" role="switch" checked={privateQuiet} aria-disabled={!!pending}
            onChange={event => { const quiet = event.target.checked; void run("preferences", () => setPrivateQuiet(quiet), actions.saved); }} />
          <span className="switch-track" aria-hidden="true" />
        </label>
      </section>}
      {["general", "chat_privacy"].includes(section) && <>
        {showSaving && <div className="settings-feedback settings-save-status" role="status">{actions.saving}</div>}
        {retryError("preferences")}
      </>}
      {section === "storage" && storageSettings}
      {section === "assistants" && assistantSettings}
      {section === "about" && <About />}
    </div>
  </section>;
}
