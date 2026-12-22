import { listen } from "@tauri-apps/api/event";
import { ArrowLeft, ChevronDown, MessageSquare, Pencil, RefreshCw, Settings, X } from "./icons";
import { Fragment, useContext, useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { FormEvent } from "react";
import { AiHistoryNotice, AiJobBubble, AiPromptBubble, AiSources, builtinAssistantName, ProviderLogo, ShareAiReply, useAiMessageMenu } from "./ai";
import { ai, aiProviders, builtinAssistantId, familyModels, hasCatalog, managed, managedProviders } from "./ai-api";
import { PlatformQuotaView, limitMessage, modelLabel } from "./platform-quota";
import type { PlatformQuota } from "./ai-api";
import { useAiTerms } from "./ai-terms";
import type { AiReply, Assistant, BuiltinModel, BuiltinSelection } from "./ai-api";
import type { ChatAiHistory } from "./chat-ai-history";
import { errorMessage } from "./api";
import type { Conversation, Directory, User } from "./api";
import { Blank, Brand, chatName, Dialog, displayName, ChatTime, People, startsTimeGroup } from "./common";
import { clearMessageSelectionOnBlank, menuItemName, useEditMenu, useMenu, useMenuAnchor } from "./context-menu";
import type { MenuItem } from "./context-menu";
import { FloatingField } from "./floating-field";
import { ComposerInput } from "./composer-input";
import { usePopupDismiss } from "./use-popup-dismiss";
import { WebSearchButton, WebSources } from "./assistant-web";
import { ThinkingEffort } from "./thinking-effort";
import { LanguageContext, t } from "./locale";
import { RichMessage } from "./rich-message";
import { windows } from "./window-chrome";

const MAX_ATTACHED_CHATS = 8;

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
    ? { provider: selection.provider, model: selection.model, name: "" }
    : assistants.find(entry => entry.provider === selection?.provider);
  const personal = assistants.filter(entry => !managed(entry.provider));
  const [models, setModels] = useState<string[]>([]);
  const [manual, setManual] = useState<string>();
  const [pickerOpen, setPickerOpen] = useState(false);
  const [catalog, setCatalog] = useState(false);
  const [quota, setQuota] = useState<PlatformQuota>();
  const [discovering, setDiscovering] = useState(false);
  const [attachedIds, setAttachedIds] = useState<string[]>([]);
  const [question, setQuestion] = useState("");
  const [searchTarget, setSearchTarget] = useState<string>();
  const destination = selection && provider && model?.web_search
    ? JSON.stringify([own.id, selection.provider, selection.model, provider.base_url]) : undefined;
  const searchEnabled = !!destination && searchTarget === destination && !attachedIds.length;

  // A one-shot choice cannot survive a provider/model change or an attachment.
  useEffect(() => { setSearchTarget(undefined); }, [destination, attachedIds.length]);
  const [sharing, setSharing] = useState<AiReply>();
  const [pending, setPending] = useState<"save" | "send">();
  const busy = !!pending;
  const sendLabel = pending === "send" ? t("Sending question", "正在发送问题") : t("Send question", "发送问题");
  const [failure, setFailure] = useState("");
  const terms = useAiTerms(() => setSearchTarget(undefined));
  const openMenu = useMenu();
  const openEditMenu = useEditMenu();
  const menuAnchor = useMenuAnchor();
  const log = useRef<HTMLDivElement>(null);
  const pickerRef = useRef<HTMLDivElement>(null);
  const pickerButton = useRef<HTMLButtonElement>(null);
  const atBottom = useRef(true);
  const discoverOrder = useRef(0);
  const activeTarget = useRef<{ provider: string; baseUrl: string } | undefined>(undefined);
  activeTarget.current = provider ? { provider: provider.provider, baseUrl: provider.base_url ?? "" } : undefined;
  const pickerId = useId();
  const failed = (error: unknown) => setFailure(errorMessage(error));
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
  }, [own.id, server, selection?.provider, selection?.model, selection?.effort, provider?.base_url,
    destination, attachedIds, attachedChats.length]);

  useEffect(() => {
    let current = true;
    let order = 0;
    const load = () => {
      const ticket = ++order;
      void ai.builtinModel().then(next => { if (current && ticket === order) setModel(next); })
        .catch(error => { if (current && ticket === order) setFailure(errorMessage(error)); });
    };
    load();
    const unlisten = listen("zibblu-builtin-settings", () => {
      if (!current) return;
      requestScope.current += 1;
      load();
    });
    return () => { current = false; void unlisten.then(stop => stop()); };
  }, [assistants]);

  useEffect(() => {
    discoverOrder.current += 1;
    setModels([]);
    setDiscovering(false);
  }, [own.id, provider?.provider, provider?.base_url]);

  useEffect(() => { setQuota(undefined); }, [own.id, server]);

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

  async function save(next: BuiltinSelection) {
    setPending("save");
    setFailure("");
    try {
      setModel(await ai.builtinModel(next));
      setManual(undefined);
    } catch (error) { failed(error); }
    finally { setPending(undefined); }
  }

  async function discover(showCatalog: boolean) {
    if (discovering || (showCatalog && !official)) return;
    const targetProvider = provider?.provider;
    const targetBase = provider?.base_url ?? "";
    const ticket = ++discoverOrder.current;
    const scope = requestScope.current;
    const isCurrent = () =>
      requestScope.current === scope && discoverOrder.current === ticket
      && activeTarget.current?.provider === targetProvider
      && (activeTarget.current?.baseUrl ?? "") === targetBase;
    setDiscovering(true);
    setFailure("");
    try {
      const resumeCatalog = showCatalog ? () => {
        if (!isCurrent()) return;
        setPickerOpen(true);
        void discover(true);
      } : undefined;
      if (!await terms.requireAcceptance(isCurrent, resumeCatalog) || !isCurrent()) return;
      if (showCatalog) {
        const live = await ai.quota();
        if (!isCurrent()) return;
        setQuota(live);
        if (!live.models.length) setFailure(t("No models available.", "暂无可用模型。"));
        return;
      }
      if (!targetProvider || managed(targetProvider)) return;
      const available = (await ai.testConnection(targetProvider, targetBase)).models;
      if (!isCurrent()) return;
      setModels(available);
      if (!available.length) setFailure(t("No models listed. Enter a model name.", "暂无可选模型，可直接填写模型名。"));
    } catch (error) {
      if (isCurrent()) {
        if (showCatalog) setQuota(undefined);
        failed(error);
      }
    } finally {
      if (discoverOrder.current === ticket) setDiscovering(false);
    }
  }

  function toggleAttachedChat(id: string) {
    setSearchTarget(undefined);
    setAttachedIds(current => {
      if (current.includes(id)) return current.filter(item => item !== id);
      if (current.length >= MAX_ATTACHED_CHATS) return current;
      return [...current, id];
    });
  }

  async function submit(event?: FormEvent) {
    event?.preventDefault();
    const trimmed = question.trim();
    if (!selection || !provider || !trimmed || oversized || busy || unavailable) return;
    const scope = requestScope.current;
    const isCurrent = () => requestScope.current === scope;
    setFailure("");
    setPending("send");
    try {
      if (!await terms.requireAcceptance(isCurrent) || !isCurrent()) return;
      setSearchTarget(undefined);
      await ai.startBuiltin(selection, provider.base_url ?? null, trimmed,
        searchEnabled ? [] : attachedChats.map(chat => chat.id), searchEnabled);
      setQuestion("");
      setAttachedIds([]);
      atBottom.current = true;
    } catch (error) {
      if (isCurrent()) {
        setSearchTarget(undefined);
        failed(error);
      }
    }
    finally { setPending(undefined); }
  }

  const remove = (id: string, kind: "prompt" | "reply" | "job") =>
    void ai.deleteLocal(builtinAssistantId, id, kind).catch(failed);
  const timeline = [
    ...prompts.map(item => ({ type: "prompt" as const, item })),
    ...replies.map(item => ({ type: "reply" as const, item })),
    ...jobs.map(item => ({ type: "job" as const, item })),
  ].sort((a, b) => a.item.created_at - b.item.created_at
    || Number(a.type !== "prompt") - Number(b.type !== "prompt")
    || a.item.id.localeCompare(b.item.id));
  let previous: number | undefined;

  useLayoutEffect(() => {
    if (log.current && atBottom.current) log.current.scrollTop = log.current.scrollHeight;
  }, [prompts, replies, jobs]);

  const modelChoices = selection && !managed(selection.provider)
    ? [...new Set([selection.model, provider?.model ?? selection.model, ...models])]
    : [];
  const hasEfforts = !!model?.efforts.length;
  const name = builtinAssistantName(remarks[builtinAssistantId]);
  const oversized = new TextEncoder().encode(question.trim()).length > 8192;
  const needsSetup = !retryHistory && !selection && timeline.length === 0;
  const active = selection && managed(selection.provider)
    ? familyModels(quota, selection.provider).find(item => item.id === selection.model) : undefined;
  const currentQuota = selection && managed(selection.provider) ? quota : undefined;
  const unavailable = !!(selection && managed(selection.provider) &&
    (!official || (currentQuota && (!active || currentQuota.paused || currentQuota.exhausted))));
  const label = selection
    ? managed(selection.provider) ? active?.name ?? aiProviders[selection.provider].label
      : selection.model + t(" · Personal", " · 个人")
    : t("Select model", "选择模型");

  function togglePicker() {
    if (!official && (!selection || managed(selection.provider))) { settings(); return; }
    const load = official && (!selection || managed(selection.provider));
    if (!pickerOpen) {
      setCatalog(load);
      setFailure("");
      if (load) void discover(true);
    }
    setPickerOpen(open => !open);
  }
  const feedback = failure && <p className="inline-error" role="alert">{failure}</p>;
  const closeManual = () => { setManual(undefined); setFailure(""); };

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
            <span className="builtin-model-label">{unavailable ? currentQuota?.exhausted || currentQuota?.paused
              ? limitMessage(currentQuota) : t("Model unavailable", "模型暂不可用") : label}</span>
            <ChevronDown size={14} aria-hidden="true" />
          </button>
          {pickerOpen && <div id={pickerId} className="builtin-model-popover" role="dialog" aria-label={t("Model selection", "模型选择")}>
            <div className="builtin-popover-section">
              <div className="builtin-popover-header">
                <span className="builtin-popover-title">{catalog ? t("Available models", "可用模型") : t("Personal settings", "个人设置")}</span>
                <div className="builtin-popover-inline-actions">
                  <button type="button" className="text-button" disabled={busy || discovering}
                    onClick={() => void discover(catalog)}>
                    <RefreshCw size={12} className={discovering ? "preview-spinner" : undefined} aria-hidden="true" />
                    {discovering ? t("Loading…", "加载中…") : t("Refresh models", "刷新模型")}
                  </button>
                  {!catalog && selection && !managed(selection.provider) && <button type="button" className="text-button" disabled={busy}
                    onClick={() => { setPickerOpen(false); setFailure(""); setManual(selection.model); }}>
                    <Pencil size={12} aria-hidden="true" />
                    {t("Enter manually", "手动输入")}
                  </button>}
                </div>
              </div>
              {catalog && quota && <>
                <PlatformQuotaView quota={quota}/>
                <div className="builtin-popover-list">
                  {managedProviders.map(id => {
                    const choices = familyModels(quota, id);
                    if (!choices.length) return null;
                    const label = aiProviders[id].label;
                    return <div key={id} className="builtin-family" role="group" aria-label={label}>
                      <div className="builtin-family-name"><ProviderLogo provider={id} decorative />{label}</div>
                      <div className="builtin-family-models">{choices.map(item => {
                        const selected = selection?.provider === id && selection.model === item.id;
                        return <button key={item.id} type="button" className="builtin-popover-item"
                          aria-pressed={selected} disabled={busy || discovering}
                          onClick={() => {
                            setPickerOpen(false);
                            pickerButton.current?.focus({ preventScroll: true });
                            if (!selected) void save({ provider: id, model: item.id, effort: null });
                          }}>
                          <span className="builtin-popover-model-id" title={item.name}>{modelLabel(item, quota.default_model)}</span>
                        </button>;
                      })}</div>
                    </div>;
                  })}
                </div>
              </>}
              {!catalog && selection && !managed(selection.provider) && <>
                <div className="builtin-popover-list builtin-popover-models">
                  {modelChoices.map(id => <button key={id} type="button" className="builtin-popover-item"
                    aria-pressed={id === selection.model} disabled={busy || discovering}
                    onClick={() => {
                      setPickerOpen(false);
                      pickerButton.current?.focus({ preventScroll: true });
                      if (id !== selection.model) void save({ ...selection, model: id, effort: null });
                    }}>
                    <span className="builtin-popover-model-id" title={id}>{id}</span>
                  </button>)}
                </div>
                {!hasEfforts && <p className="builtin-popover-note">{t("Thinking effort can’t be changed here.", "此模型无法手动调节思考强度。")}</p>}
              </>}
            </div>
            {personal.length > 0 && <>
              <div className="builtin-popover-divider" role="separator" />
              {official && !catalog && <button type="button" className="text-button" disabled={busy || discovering}
                onClick={() => { setCatalog(true); void discover(true); }}>
                {t("Available models", "可用模型")}
              </button>}
              <div className="builtin-popover-section">
                {catalog && <div className="builtin-popover-title">{t("Personal settings", "个人设置")}</div>}
                <div className="builtin-popover-list">
                  {personal.map(entry => {
                    const selected = selection?.provider === entry.provider;
                    return <button key={entry.provider} type="button" className="builtin-popover-item"
                      aria-pressed={selected} disabled={busy || discovering} onClick={() => {
                        setFailure("");
                        setCatalog(false);
                        if (!selected) void save({ provider: entry.provider, model: entry.model, effort: null });
                      }}>
                      <ProviderLogo provider={entry.provider} decorative />
                      <span className="builtin-popover-copy">
                        <strong>{aiProviders[entry.provider].label}</strong>
                        <small>{selected ? selection.model : entry.model}</small>
                      </span>
                    </button>;
                  })}
                </div>
              </div>
            </>}
            {feedback}
          </div>}
        </div>
      </div>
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
                  {type === "prompt" ? <AiPromptBubble builtin prompt={item} sender={own} menu={menu(item.prompt_text, () => remove(item.id, type))} />
                    : type === "job" ? <AiJobBubble job={item} onCancel={id => void ai.cancelJob(id).catch(failed)}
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
          {!pickerOpen && manual === undefined && feedback}
          {oversized && <div className="inline-error" role="alert">{t("Question too long. Shorten it and try again.", "问题太长，请缩短后再发。")}</div>}
          <div className="composer-box">
            {attachedChats.length > 0 && <div className="builtin-attached-chats" role="list"
              aria-label={t("Attached ordinary chats", "本次关联的普通聊天")}>
              {attachedChats.map(chat => <AttachedChat key={chat.id} chat={chat} busy={busy}
                remove={() => toggleAttachedChat(chat.id)} />)}
            </div>}
            <ComposerInput variant="assistant" readOnly={pending === "send"}
              label={searchEnabled ? t("Ask with web search", "联网提问") : t("Ask assistant", "询问助手")}
              shortLabel={searchEnabled ? t("Search", "搜索") : t("Ask", "提问")}
              value={question} onChange={event => setQuestion(event.currentTarget.value)}
              onContextMenu={windows ? event => openEditMenu(event, async () => {}) : undefined}
              sendLabel={sendLabel} sending={pending === "send"} sendDisabled={!provider || !question.trim() || oversized || busy || unavailable}
              attach={{
                label: t("Attach ordinary chat", "关联普通聊天"),
                title: searchEnabled ? t("Turn off web search to attach chats", "关闭联网搜索后可关联聊天")
                  : attachableChats.size ? undefined : t("No ordinary chats available", "暂无可关联的普通聊天"),
                expanded: menuAnchor?.classList.contains("builtin-attach-button") ?? false,
                disabled: busy || searchEnabled || !attachableChats.size,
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
              {hasEfforts && model && <ThinkingEffort key={model.selection.provider + "/" + model.selection.model}
                efforts={model.efforts} effort={model.selection.effort} busy={busy}
                save={effort => save({ ...model.selection, effort })} />}
            </ComposerInput>
          </div>
        </form>
      </div>
    </div>
    {manual !== undefined && selection && <Dialog title={t("Choose model", "选择模型")} close={closeManual} closeDisabled={busy}>
      <form onSubmit={event => { event.preventDefault(); void save({ ...selection, model: manual, effort: null }); }}>
        <FloatingField label={t("Model name", "模型名")} value={manual} onChange={event => setManual(event.currentTarget.value)} maxLength={256} required autoFocus readOnly={busy} />
        {feedback}
        <div className="dialog-actions">
          <button type="button" className="button subtle" disabled={busy} onClick={closeManual}>{t("Cancel", "取消")}</button>
          <button type="submit" className="button primary" disabled={busy || !manual.trim()}>{busy ? t("Saving…", "保存中…") : t("Save", "保存")}</button>
        </div>
      </form>
    </Dialog>}
    {terms.dialog}
    {sharing && <ShareAiReply reply={sharing} members={[]} own={own.id} destinations={chats} close={() => setSharing(undefined)} published={async () => {
      await refresh(); setSharing(undefined);
    }} />}
  </section>;
}
