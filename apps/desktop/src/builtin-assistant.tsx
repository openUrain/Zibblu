import { getCurrentWindow } from "@tauri-apps/api/window";
import { listen } from "@tauri-apps/api/event";
import { ArrowLeft, Clock, Plus, ChevronDown, MessageSquare, RefreshCw, Settings, Paperclip, X } from "./icons";
import { Fragment, useContext, useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { FormEvent } from "react";
import { useAssistantFiles } from "./use-assistant-files";
import { AiFileChips, MAX_FILES, AiHistoryNotice, AiJobBubble, AiPromptBubble, AiSources, builtinAssistantName, ProviderLogo, ProviderTabs, ShareAiReply, useAiMessageMenu } from "./ai";
import { ai, aiProviders, builtinAssistantId, familyModels, hasCatalog, managed, managedProviders, providerLabel } from "./ai-api";
import { PlatformQuotaView, limitMessage, modelLabel } from "./platform-quota";
import type { AiProvider, PlatformQuota, Thread, ThreadList } from "./ai-api";
import { useModelCatalog } from "./use-model-catalog";
import { useAiTerms } from "./ai-terms";
import type { AiJob, AiReply, Assistant, BuiltinModel, BuiltinSelection } from "./ai-api";
import type { ChatAiHistory } from "./chat-ai-history";
import { errorMessage } from "./api";
import { canReselectAiFiles } from "./app-errors";
import type { Conversation, Directory, User } from "./api";
import { Blank, Brand, Dialog, chatName, displayName, ChatTime, People, startsTimeGroup } from "./common";
import { clearMessageSelectionOnBlank, menuItemName, useEditMenu, useMenu, useMenuAnchor } from "./context-menu";
import type { MenuItem } from "./context-menu";
import { ComposerInput } from "./composer-input";
import { usePopupDismiss } from "./use-popup-dismiss";
import { WebSearchButton, WebSources } from "./assistant-web";
import { LanguageContext, t } from "./locale";
import { RichMessage } from "./rich-message";
import { windows } from "./window-chrome";

function newThread(temporary = false): Thread { return { id: crypto.randomUUID(), temporary }; }

export function threadPromptIds(data: ThreadList, thread: Thread, existing: string[]) {
  if (thread.temporary) return new Set(data.prompts.map(p => p.id));
  if (thread.id) return new Set(data.threads.find(row => row.id === thread.id)?.prompts ?? []);
  const assigned = new Set(data.threads.flatMap(row => row.prompts));
  return new Set(existing.filter(id => !assigned.has(id)));
}

const MAX_ATTACHED_CHATS = 8;

export function AssistantModelChoices({ quota, selection, disabled, select }: {
  quota: PlatformQuota; selection?: BuiltinSelection; disabled: boolean;
  select: (choice: BuiltinSelection) => void;
}) {
  const [browsing, setBrowsing] = useState<AiProvider>();
  const provider = browsing ?? selection?.provider
    ?? managedProviders.find(id => familyModels(quota, id).some(m => m.id === quota.default_model))
    ?? managedProviders.find(id => familyModels(quota, id).length) ?? managedProviders[0];
  const choices = familyModels(quota, provider);
  return <>
    <ProviderTabs provider={provider} quota={quota} disabled={disabled} onChange={setBrowsing} />
    <div className="builtin-popover-list" key={provider} role="group" aria-label={aiProviders[provider].label}>
      {choices.map(item => {
        const selected = selection?.provider === provider && selection.model === item.id;
        return <button key={item.id} type="button" className="builtin-popover-item"
          aria-pressed={selected} disabled={disabled || quota.ai_allowed === false}
          onClick={() => select({ provider, model: item.id })}>
          <span className="builtin-popover-model-id" title={item.name}>{modelLabel(item, quota.default_model)}</span>
        </button>;
      })}
      {!choices.length && quota.ai_allowed !== false &&
        <p className="builtin-popover-note" role="status">{t("No models available", "暂无可用模型")}</p>}
    </div>
    <PlatformQuotaView quota={quota} />
  </>;
}

type ChatChoice = { id: string; label: string; detail?: string };
const nameKey = (text: string) => text.normalize("NFKC").trim().replace(/\s+/g, " ").toLowerCase();

export function attachmentChoices(chats: Conversation[], ownId: string, remarks: Directory["remarks"]) {
  const choices = new Map<string, ChatChoice>();
  const byName = new Map<string, Conversation[]>();
  for (const chat of chats) {
    if (chat.id === builtinAssistantId || choices.has(chat.id)) continue;
    const label = chatName(chat, ownId, remarks);
    choices.set(chat.id, { id: chat.id, label });
    const key = nameKey(label);
    if (!byName.has(key)) byName.set(key, []);
    byName.get(key)!.push(chat);
  }
  // Distinguish names using directory data only. Never preview a chat to identify it.
  for (const group of byName.values()) {
    if (group.length === 1) continue;
    const memberships = new Map<string, number>();
    for (const chat of group) {
      if (chat.title === null) continue;
      for (const { id } of chat.members) memberships.set(id, (memberships.get(id) ?? 0) + 1);
    }
    const byDetail = new Map<string, ChatChoice[]>();
    for (const chat of group) {
      const choice = choices.get(chat.id)!;
      const others = chat.members.filter(member => member.id !== ownId);
      if (chat.title === null) {
        choice.detail = others[0] ? "@" + others[0].handle : t("Direct chat", "单聊");
      } else {
        const count = chat.members.length;
        // Shared founders are often first in both groups. Prefer the most distinctive members.
        others.sort((a, b) => memberships.get(a.id)! - memberships.get(b.id)!);
        const names = others.slice(0, 2).map(member => {
          const name = displayName(member, remarks);
          return nameKey(name) === nameKey(choice.label) ? member.handle : name;
        }).join(t(", ", "、"));
        choice.detail = [t("Group of " + count, "群聊 · " + count + " 人"), names].filter(Boolean).join(" · ");
      }
      const key = nameKey(choice.detail);
      if (!byDetail.has(key)) byDetail.set(key, []);
      byDetail.get(key)!.push(choice);
    }
    // Number genuinely identical descriptions in stable ID order, not current activity order.
    for (const matching of byDetail.values()) {
      if (matching.length < 2) continue;
      matching.sort((a, b) => a.id.localeCompare(b.id));
      matching.forEach((choice, index) => { choice.detail += " #" + (index + 1); });
    }
  }
  return choices;
}

export function AttachedChat({ chat, busy, remove }: { chat: ChatChoice; busy: boolean; remove: () => void }) {
  const label = menuItemName(chat);
  return <span className="builtin-chat-chip" role="listitem">
    <MessageSquare size={13} aria-hidden="true" />
    <span title={label}><bdi>{chat.label}</bdi>{chat.detail && <small dir="auto">{chat.detail}</small>}</span>
    <button type="button" className="builtin-chat-chip-remove" disabled={busy}
      aria-label={t("Remove", "移除") + " " + label} onClick={remove}>
      <X size={13} aria-hidden="true" />
    </button>
  </span>;
}

export function BuiltinAssistant({ server, own, hidden, recalled, assistants, chats, prompts, replies, jobs, ready, retryHistory, settings, refresh, back }: ChatAiHistory & {
  server: string; own: User; assistants: Assistant[]; chats: Conversation[]; hidden: ReadonlySet<number>; recalled: ReadonlySet<number>;
  settings: () => void; refresh: () => Promise<void>; back: () => void;
}) {
  const { remarks } = useContext(People);
  const official = hasCatalog(server);
  const [openedAt] = useState(Date.now);
  const [model, setModel] = useState<BuiltinModel | null>(null);
  const selection = model?.selection;
  const provider: Assistant | undefined = selection && managed(selection.provider)
    ? { provider: selection.provider, model: selection.model, name: "" } : undefined;
  const [pickerOpen, setPickerOpen] = useState(false);
  const { quota, loading: discovering, failure: catalogError, refresh: discover } = useModelCatalog(server, own.id);
  const [attachedIds, setAttachedIds] = useState<string[]>([]);
  const [question, setQuestion] = useState("");
  const [searchTarget, setSearchTarget] = useState<string>();
  const destination = selection && provider && !quota?.paused && !quota?.exhausted && familyModels(quota, selection.provider).some(m => m.id === selection.model && m.capabilities.includes("web_search"))
    ? JSON.stringify([own.id, selection.provider, selection.model]) : undefined;
  const searchEnabled = !!destination && searchTarget === destination && !attachedIds.length;

  // A one-shot choice cannot survive a provider/model change or an attachment.
  useEffect(() => { setSearchTarget(undefined); }, [destination, attachedIds.length]);
  const [sharing, setSharing] = useState<AiReply>();
  const [pending, setPending] = useState<"send">();
  const saveQueue = useRef(Promise.resolve());
  const version = useRef(0);
  const saved = useRef<BuiltinModel | null>(null);
  const owner = JSON.stringify([server, own.id]);
  const currentOwner = useRef(owner);
  const writing = useRef(false);
  const sendLabel = pending === "send" ? t("Sending question", "正在发送问题") : t("Send question", "发送问题");
  const [failure, setFailure] = useState("");
  const requireAiNotice = useAiTerms();
  const openMenu = useMenu();
  const openEditMenu = useEditMenu();
  const menuAnchor = useMenuAnchor();
  const log = useRef<HTMLDivElement>(null);
  const pickerRef = useRef<HTMLDivElement>(null);
  const pickerButton = useRef<HTMLButtonElement>(null);
  const atBottom = useRef(true);
  const pickerId = useId();
  const failed = (error: unknown) => setFailure(errorMessage(error));
  const local = useAssistantFiles(owner, !!pending, failed);
  const [thread, setThread] = useState<Thread>();
  const [listing, setListing] = useState<ThreadList>();
  const [edit, setEdit] = useState<"rename" | "delete">();
  const [title, setTitle] = useState("");
  const current = listing?.threads.find(row => row.id === thread?.id);
  const temporary = thread?.temporary ? thread.id : undefined;
  const legacy = thread?.id === "";
  useEffect(() => {
    let active = true;
    void ai.threads(own.id, temporary).then(data => {
      if (!active) return;
      setListing(data);
      setThread(previous => previous ?? (data.threads.length ? { id: data.threads[0].id, temporary: false } : newThread()));
    }).catch(error => { if (active) failed(error); });
    return () => { active = false; };
  }, [owner, prompts, replies, temporary]);
  useEffect(() => () => {
    if (temporary) void ai.editThread(own.id, { id: temporary, temporary: true }).catch(() => {});
  }, [owner, temporary]);
  const ids = listing && thread ? threadPromptIds(listing, thread, [
    ...prompts.map(p => p.id), ...replies.map(r => r.prompt_id),
  ]) : new Set<string>();
  const visibleJobs = jobs.filter(job => ids.has(job.prompt_id));
  const running = visibleJobs.some(job => job.phase !== "failed");
  const confirmation = visibleJobs.find(job => job.phase === "confirm_image" || job.phase === "confirm_query");
  const reverse = confirmation?.phase === "confirm_image";
  const decide = (allow: boolean) => {
    if (confirmation) void ai.confirmLookup(own.id, confirmation.id, allow).catch(failed);
  };
  const busy = !!pending || local.reading;
  const menu = useAiMessageMenu(failed);
  const language = useContext(LanguageContext);
  const attachableChats = useMemo(() => attachmentChoices(chats, own.id, remarks), [chats, own.id, remarks, language]);
  const attachedChats = attachedIds
    .map(id => attachableChats.get(id))
    .filter((chat): chat is ChatChoice => Boolean(chat));

  // A local terms lookup may finish after this view or its destination changed.
  // Invalidate the original action even when the user switches away and back.
  const requestScope = useRef(0);
  useLayoutEffect(() => () => {
    requestScope.current += 1;
  }, [own.id, server, selection?.provider, selection?.model,
    destination, attachedIds, attachedChats.length, local.files, thread?.id]);

  useLayoutEffect(() => {
    currentOwner.current = owner;
    setThread(undefined); setListing(undefined); setEdit(undefined);
    saved.current = null;
    setModel(null);
    setFailure("");
    setQuestion("");
    setAttachedIds([]);
    setPending(undefined);
    writing.current = false;
    return () => { currentOwner.current = ""; version.current += 1; };
  }, [owner]);

  useEffect(() => {
    let current = true;
    let order = 0;
    const load = () => {
      const ticket = ++order;
      const revision = version.current;
      if (writing.current) return;
      void ai.builtinModel().then(next => {
        if (current && ticket === order && revision === version.current) {
          saved.current = next;
          setModel(next);
        }
      }).catch(error => { if (current && ticket === order && revision === version.current) failed(error); });
    };
    load();
    const unlisten = listen<string>("zibblu-builtin-settings", event => {
      if (!current || event.payload === getCurrentWindow().label) return;
      requestScope.current += 1;
      load();
    });
    return () => { current = false; void unlisten.then(stop => stop()); };
  }, [assistants, own.id, server]);

  useEffect(() => {
    const unlisten = listen("zibblu-ai-access-changed", () => {
      requestScope.current += 1;
      setAttachedIds([]);
      local.clear();
      setSearchTarget(undefined);
    });
    return () => { void unlisten.then(stop => stop()); };
  }, []);

  useEffect(() => {
    const valid = new Set(chats.filter(chat => chat.id !== builtinAssistantId).map(chat => chat.id));
    setAttachedIds(current => {
      const next = current.filter(id => valid.has(id));
      return next.length === current.length ? current : next;
    });
  }, [chats]);

  usePopupDismiss(pickerOpen, pickerRef, setPickerOpen);
  useEffect(() => {
    if (!pickerOpen) return;
    function dismissKey(event: globalThis.KeyboardEvent) {
      if (event.key === "Escape") {
        event.preventDefault();
        setPickerOpen(false);
        pickerButton.current?.focus({ preventScroll: true });
      }
    }
    document.addEventListener("keydown", dismissKey);
    return () => {
      document.removeEventListener("keydown", dismissKey);
    };
  }, [pickerOpen]);

  function save(next: BuiltinSelection) {
    const revision = ++version.current;
    writing.current = true;
    setFailure("");
    setModel({ selection: next });
    const action = saveQueue.current.then(async () => {
      if (currentOwner.current !== owner || version.current !== revision) return;
      try {
        const persisted = await ai.builtinModel(next, own.id);
        if (currentOwner.current !== owner) return;
        saved.current = persisted;
        if (version.current === revision) setModel(persisted);
      } catch (error) {
        if (currentOwner.current === owner && version.current === revision) {
          setModel(saved.current);
          failed(error);
        }
      } finally {
        if (version.current === revision) writing.current = false;
      }
    });
    saveQueue.current = action;
    return action;
  }

  function toggleAttachedChat(id: string) {
    setSearchTarget(undefined);
    setAttachedIds(current => {
      if (current.includes(id)) return current.filter(item => item !== id);
      if (current.length >= MAX_ATTACHED_CHATS) return current;
      return [...current, id];
    });
  }

  function switchThread(next: Thread) {
    if (next.id === thread?.id) return;
    requestScope.current++;
    atBottom.current = true;
    setFailure(""); setQuestion(""); setAttachedIds([]); setSearchTarget(undefined);
    local.clear(); setThread(next); setEdit(undefined);
    if (temporary) setListing(data => data && { ...data, prompts: [], replies: [] });
  }

  function historyMenu(anchor: HTMLElement) {
    const items: MenuItem[] = [
      { label: t("Temporary chat", "临时对话"), checked: !!temporary, action: () => switchThread(newThread(true)) },
    ];
    if (thread && current) items.push(
      { label: t("Rename", "重命名"), action: () => { setTitle(current.title); setEdit("rename"); } },
      { label: t("Delete conversation", "删除对话"), danger: true, action: () => setEdit("delete") },
    );
    listing?.threads.forEach((row, i) => items.push({ label: row.title || t("Untitled", "未命名对话"),
      id: row.id, checked: thread?.id === row.id, divider: i === 0,
      action: () => switchThread({ id: row.id, temporary: false }) }));
    const known = new Set(listing?.threads.flatMap(row => row.prompts));
    if (prompts.some(p => !known.has(p.id)) || replies.some(r => !known.has(r.prompt_id))) items.push({
      label: t("Earlier messages", "旧版记录"), divider: true, checked: legacy, action: () => switchThread({ id: "", temporary: false }),
    });
    openMenu(anchor, items);
  }

  async function updateThread() {
    if (!thread || !edit) return;
    try {
      await ai.editThread(own.id, thread, edit === "rename" ? title.trim() : undefined);
      if (edit === "delete") switchThread(newThread());
      setEdit(undefined);
    } catch (error) { setEdit(undefined); failed(error); }
  }

  async function submit(event?: FormEvent) {
    event?.preventDefault();
    const trimmed = question.trim();
    if (!thread || running || !selection || !provider || !trimmed || oversized || busy || unavailable) return;
    const scope = requestScope.current;
    const isCurrent = () => requestScope.current === scope;
    setFailure("");
    setPending("send");
    try {
      await Promise.all([requireAiNotice(), saveQueue.current]);
      const stored = saved.current?.selection;
      if (!isCurrent() || currentOwner.current !== owner || stored?.model !== selection.model
        || stored.provider !== selection.provider) return;
      setSearchTarget(undefined);
      const target = legacy ? newThread() : thread;
      await ai.startBuiltin(selection, trimmed,
        searchEnabled ? [] : attachedChats.map(chat => chat.id), searchEnabled, own.id, target, local.selection);
      if (currentOwner.current !== owner) return;
      if (legacy) setThread(target);
      setQuestion("");
      setAttachedIds([]);
      local.clear();
      atBottom.current = true;
    } catch (error) {
      if (isCurrent()) {
        setSearchTarget(undefined);
        failed(error);
      }
    }
    finally { if (currentOwner.current === owner) setPending(undefined); }
  }

  const remove = (id: string, kind: "prompt" | "reply" | "job") =>
    void ai.deleteLocal(builtinAssistantId, id, kind).catch(failed);
  const timeline = [
    ...(temporary ? listing?.prompts ?? [] : prompts).filter(p => ids.has(p.id)).map(item => ({ type: "prompt" as const, item })),
    ...(temporary ? listing?.replies ?? [] : replies).filter(r => ids.has(r.prompt_id)).map(item => ({ type: "reply" as const, item })),
    ...visibleJobs.map(item => ({ type: "job" as const, item })),
  ].sort((a, b) => a.item.created_at - b.item.created_at
    || Number(a.type !== "prompt") - Number(b.type !== "prompt")
    || a.item.id.localeCompare(b.item.id));
  let previous: number | undefined;

  useLayoutEffect(() => {
    if (log.current && atBottom.current) log.current.scrollTop = log.current.scrollHeight;
  }, [prompts, replies, jobs, thread, listing]);

  const name = temporary ? t("Temporary chat", "临时对话") : legacy ? t("Earlier messages", "旧版记录")
    : current?.title || builtinAssistantName(remarks[builtinAssistantId]);
  const oversized = new TextEncoder().encode(question.trim()).length > 8192;
  const needsSetup = !retryHistory && !selection && timeline.length === 0;
  const active = selection && managed(selection.provider)
    ? familyModels(quota, selection.provider).find(item => item.id === selection.model) : undefined;
  const currentQuota = selection && managed(selection.provider) ? quota : undefined;
  const unavailable = !!(selection && managed(selection.provider) &&
    (!official || (currentQuota && (!active || currentQuota.ai_allowed === false || currentQuota.paused || currentQuota.exhausted))));
  const label = selection
    ? active?.name ?? providerLabel(assistants, selection.provider)
    : t("Select model", "选择模型");

  function editFileQuestion(job: AiJob) {
    if (job.phase !== "failed" || !canReselectAiFiles(job.error) || !provider || unavailable
      || busy || searchEnabled || question || local.files.length || attachedIds.length) return;
    const prompt = prompts.find(item => item.id === job.prompt_id);
    if (!prompt?.files?.length || prompt.chats?.length) return;
    return () => {
      // Only the question can be reused. Files need a fresh selection and a separate Send.
      setFailure("");
      setQuestion(prompt.prompt_text);
      void local.add();
    };
  }

  function togglePicker() {
    if (!official) { settings(); return; }
    if (!pickerOpen) {
      setFailure("");
      if (!discovering) void discover();
    }
    setPickerOpen(open => !open);
  }
  const feedback = (failure || catalogError) && <p className="inline-error" role="alert">{failure || catalogError}</p>;

  return <section className="chat-view builtin-assistant" aria-label={name}>
    <header className="chat-header">
      <button className="icon-button mobile-back" type="button" aria-label={t("Back to chats", "返回聊天列表")} onClick={back}>
        <ArrowLeft size={20} />
      </button>
      <div className="chat-heading builtin-heading">
        <Brand avatar />
        <h2><span className="chat-title" title={name}>{name}</span></h2>
        <div className="builtin-model-picker" ref={pickerRef}>
          <button ref={pickerButton} type="button" className="builtin-model-trigger"
            aria-haspopup="dialog" aria-expanded={pickerOpen} aria-controls={pickerOpen ? pickerId : undefined}
            disabled={busy} title={label} onClick={togglePicker}>
            {selection && <ProviderLogo provider={selection.provider} />}
            <span className="builtin-model-label">{unavailable ? currentQuota?.exhausted || currentQuota?.paused || currentQuota?.ai_allowed === false
              ? limitMessage(currentQuota) : t("Model unavailable", "模型暂不可用") : label}</span>
            <ChevronDown size={14} aria-hidden="true" />
          </button>
          {pickerOpen && <div id={pickerId} className="builtin-model-popover" role="dialog" aria-label={t("Model selection", "模型选择")}>
            <div className="builtin-popover-section">
              <div className="builtin-popover-header">
                <span className="builtin-popover-title">{t("Available models", "可用模型")}</span>
                <div className="builtin-popover-inline-actions">
                  <button type="button" className="text-button" disabled={busy || discovering}
                    onClick={() => void discover(true)}>
                    <RefreshCw size={12} className={discovering ? "preview-spinner" : undefined} aria-hidden="true" />
                    {discovering ? t("Loading…", "加载中…") : t("Refresh models", "刷新模型")}
                  </button>
                </div>
              </div>
              {quota && <AssistantModelChoices quota={quota} selection={selection} disabled={busy}
                select={choice => {
                  setPickerOpen(false);
                  pickerButton.current?.focus({ preventScroll: true });
                  if (choice.provider !== selection?.provider || choice.model !== selection.model) void save(choice);
                }} />}
            </div>
            {feedback}
          </div>}
        </div>
      </div>
      <button type="button" className="icon-button" title={t("New chat", "新对话")} aria-label={t("New chat", "新对话")}
        disabled={busy} onClick={() => switchThread(newThread())}><Plus size={20} /></button>
      <button type="button" className="icon-button" title={t("Chat history", "历史对话")} aria-label={t("Chat history", "历史对话")}
        disabled={busy || !listing} aria-haspopup="menu" onClick={event => historyMenu(event.currentTarget)}><Clock size={19} /></button>
      <button type="button" className="icon-button" aria-label={t("AI assistant settings", "AI 助手设置")}
        title={t("AI assistant settings", "AI 助手设置")} onClick={settings}>
        <Settings size={20} />
      </button>
    </header>
    <div className="chat-content">
      <div className="chat-messages">
        {retryHistory && <AiHistoryNotice retry={retryHistory} />}
        <div className="timeline-wrap">
          <div className="timeline" ref={log} onPointerDown={clearMessageSelectionOnBlank} onScroll={event => {
            const element = event.currentTarget;
            atBottom.current = element.scrollHeight - element.scrollTop - element.clientHeight < 100;
          }}>
            {ready && !retryHistory && !timeline.length && !pickerOpen && <Blank icon={<Brand avatar />} title={needsSetup
              ? t("Choose a model to start", "选择模型后即可提问") : t("Ask Zibblu Assistant", "向 Zibblu 助手提问")}>
              {needsSetup && <button type="button" className="button primary" onClick={togglePicker}>
                {official ? t("View available models", "查看可用模型") : t("Choose model", "选择模型")}
              </button>}
            </Blank>}
            <div className="messages" role="log" aria-busy={!ready} aria-label={t("Assistant messages", "助手消息")}>
              {timeline.map(({ item, type }) => {
                const time = item.created_at;
                const heading = startsTimeGroup(time, previous);
                previous = time;
                return <Fragment key={type + item.id}>
                  {heading && <div className="day-divider"><ChatTime value={time} /></div>}
                  {type === "prompt" ? <AiPromptBubble builtin prompt={item} sender={own} conversations={chats} menu={menu(item.prompt_text, () => remove(item.id, type))} />
                    : type === "job" ? <AiJobBubble job={item} onCancel={id => void ai.cancelJob(id).catch(failed)}
                        onEditFileQuestion={editFileQuestion(item)}
                        onDismiss={id => remove(id, "job")} menu={menu(undefined, () => remove(item.id, type))} />
                    : <div className={time >= openedAt ? "message-row message-arrival" : "message-row"} tabIndex={0} aria-haspopup="menu"
                        {...menu(item.text, () => remove(item.id, type), managed(item.provider) ? undefined : () => setSharing(item))}>
                        <ProviderLogo provider={item.provider} />
                        <div className="message-body">
                          <div className="message-content"><RichMessage text={item.text} cacheKey={item} webSources={item.web_sources} /></div>
                          <WebSources sources={item.web_sources} />
                          <AiSources hidden={hidden} recalled={recalled} sources={item.sources ?? []} failed={failed} open={number => {
                            void ai.source(item.id, number).catch(failed);
                          }} />
                        </div>
                      </div>}
                </Fragment>;
              })}
            </div>
          </div>
        </div>
        <form className="composer" onSubmit={event => void submit(event)}>
          {(temporary || legacy) && <small className="muted">{temporary
            ? t("Cleared when you leave. Model usage still counts.", "离开后清除临时对话，模型调用仍计入额度。")
            : t("Your next message starts a new chat.", "旧版记录仅供查看，发送消息将开启新对话。")}</small>}
          {!pickerOpen && feedback}
          {oversized && <div className="inline-error" role="alert">{t("Question too long. Shorten it and try again.", "问题太长，请缩短后再发。")}</div>}
          <div className="composer-box">
            {attachedChats.length > 0 && <div className="builtin-attached-chats" role="list"
              aria-label={t("Attached ordinary chats", "本次关联的普通聊天")}>
              {attachedChats.map(chat => <AttachedChat key={chat.id} chat={chat} busy={busy}
                remove={() => toggleAttachedChat(chat.id)} />)}
            </div>}
            <AiFileChips files={local.files} remove={file => void local.remove(file)} disabled={busy} />
            {local.reading && <div className="ai-section-line" role="status">
              <small className="muted">{t("Preparing files…", "正在准备文件…")}</small>
              <button className="text-button" type="button" onClick={local.clear}>{t("Cancel", "取消")}</button>
            </div>}
            <ComposerInput variant="assistant" readOnly={pending === "send"}
              label={searchEnabled ? t("Ask with web search", "联网提问") : t("Ask assistant", "询问助手")}
              shortLabel={searchEnabled ? t("Search", "搜索") : t("Ask", "提问")}
              value={question} onChange={event => setQuestion(event.currentTarget.value)}
              onPaste={local.onPaste} onKeyDown={local.onKeyDown}
              onContextMenu={windows ? event => openEditMenu(event, local.pasteClipboard) : undefined}
              sendLabel={sendLabel} sending={pending === "send"} sendDisabled={!thread || running || !provider || !question.trim() || oversized || busy || unavailable}
              attach={{
                label: t("Add files or chats", "添加文件或关联聊天"),

                expanded: menuAnchor?.classList.contains("builtin-attach-button") ?? false,
                disabled: busy,
                onClick: event => {
                  const items: MenuItem[] = Array.from(attachableChats.values(), chat => {
                    const selected = attachedIds.includes(chat.id);
                    return {
                      ...chat,
                      checked: selected,
                      disabled: !selected && attachedIds.length >= MAX_ATTACHED_CHATS,
                      action: () => toggleAttachedChat(chat.id),
                    };
                  });
                  items.unshift({
                    label: t("Add file", "添加文件"), icon: <Paperclip size={15} />,
                    disabled: local.files.length >= MAX_FILES,
                    action: () => { setFailure(""); void local.add(); },
                  });
                  if (attachedIds.length > 1) {
                    items.push({
                      label: t("Detach all chats", "取消全部关联"),
                      icon: <X size={15} />,
                      divider: true,
                      action: () => setAttachedIds([]),
                    });
                  }
                  openMenu(event.currentTarget, items);
                },
              }}>
              {provider && model && <WebSearchButton enabled={searchEnabled} supported={!!destination}
                attached={!!attachedIds.length} busy={busy}
                onToggle={() => setSearchTarget(searchEnabled ? undefined : destination)} />}
            </ComposerInput>
          </div>
        </form>
      </div>
    </div>
    {confirmation && <Dialog title={reverse ? t("Find matching images?", "查找这张图的出处？") : t("Search the web?", "联网查询？")} close={() => decide(false)}>
      <p>{reverse ? t("Send a re-encoded copy to Google Cloud Vision for this search only. No filename, question or history is sent to Google.",
        "仅本次向 Google Cloud Vision 发送重新编码的图片，不附带文件名、问题或聊天记录。")
        : t("Only these keywords will go to web search.", "本次只将以下关键词交给联网搜索。")}</p>
      <p className="lookup-detail" dir="auto">{confirmation.status_text}</p>
      <small className="muted">{t("Counts toward your weekly quota.", "本次查询计入周额度。")}</small>
      <div className="dialog-actions">
        <button className="button subtle" onClick={() => decide(false)}>{t("Answer without searching", "仅根据现有内容回答")}</button>
        <button className="button primary" onClick={() => decide(true)}>{reverse ? t("Send image once", "同意本次搜图") : t("Search", "搜索")}</button>
      </div>
    </Dialog>}
    {edit && <Dialog title={edit === "rename" ? t("Rename", "重命名") : t("Delete conversation", "删除对话")} close={() => setEdit(undefined)}>
      {edit === "rename" ? <input className="input" maxLength={80} value={title} aria-label={t("Title", "对话名称")}
        onChange={event => setTitle(event.target.value)} /> :
        <p>{t("Delete this chat and its local attachments? This cannot be undone.", "删除本次对话及其本机附件副本？此操作无法撤销。")}</p>}
      <div className="dialog-actions">
        <button className="button subtle" onClick={() => setEdit(undefined)}>{t("Cancel", "取消")}</button>
        <button className={edit === "rename" ? "button primary" : "button danger"} disabled={edit === "rename" && !title.trim()}
          onClick={() => void updateThread()}>{edit === "rename" ? t("Save", "保存") : t("Delete", "删除")}</button>
      </div>
    </Dialog>}
    {sharing && <ShareAiReply reply={sharing} members={[]} own={own.id} destinations={chats} close={() => setSharing(undefined)} published={async () => {
      await refresh(); setSharing(undefined);
    }} />}
  </section>;
}
