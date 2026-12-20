import { ModelCapabilities, PlatformQuotaView, modelLabel } from "./platform-quota";
import type { PlatformQuota } from "./ai-api";
import { FloatingField } from "./floating-field";
import { Selector } from "./selector";
import {
  AtSign, Bot, ChevronRight, CircleAlert, Clock3, FileText, ListChecks,
  Copy, LockKeyhole, MessageSquare, Paperclip, RotateCcw, Send, Trash2, X,
} from "./icons";
import { useCallback, useContext, useEffect, useId, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import type { FormEvent } from "react";
import {
  ai, aiProviders, builtinAssistantId, familyModel, familyModels, hasCatalog, managed, managedProviders, personalProviders,
} from "./ai-api";
import { aiTermsLabel, useAiTerms } from "./ai-terms";
import type {
  AiFile, AiJob, AiPreview, AiPrompt, AiProvider, AiReply, AiScope, AiSource, Assistant,
} from "./ai-api";
import { api, errorMessage } from "./api";
import { decimalSize, splitFileName } from "./file-labels";
import { actions, appLanguage, t } from "./locale";
import { RichMessage } from "./rich-message";
import { messageSummary } from "./rich-markdown";
import type { Attachment, Conversation, Message, User } from "./api";
import { bytes, chatName, Choice, ChatTime, Dialog, People, PersonAvatar, SegmentedControl, displayName } from "./common";
import { copyText, useRowMenu } from "./context-menu";

const MAX_MESSAGES = 60;
const MAX_FILES = 3;

export function AiHistoryNotice({ retry }: { retry: () => Promise<void> }) {
  const [busy, setBusy] = useState(false);
  const label = t("Reload local assistant history", "重新加载本机助手记录");
  return <div className="ai-history-notice">
    <span role="status">{t("Some assistant messages couldn’t load.", "部分助手记录未能加载")}</span>
    <button className="icon-button" type="button" aria-label={label} title={label} aria-busy={busy} disabled={busy}
      onClick={() => { setBusy(true); void retry().finally(() => setBusy(false)); }}>
      <RotateCcw size={16} className={busy ? "preview-spinner" : undefined} />
    </button>
  </div>;
}

function attachmentTypeDisplay(file: Attachment): string {
  if (file.kind === "folder") return t("Folder", "文件夹");
  const ext = file.name.split(".").pop()?.toUpperCase();
  return ext && ext !== file.name.toUpperCase() ? ext : t("File", "文件");
}

function FileLabel({ name }: { name: string }) {
  const [stem, ext] = splitFileName(name);
  return <span className="ai-file-name file-name" title={name} dir="ltr">
    <strong dir="auto">{stem}</strong>{ext && <strong>{ext}</strong>}
  </span>;
}

export function ProviderLogo({ provider, decorative }: { provider: AiProvider; decorative?: boolean }) {
  const { label, icon } = aiProviders[provider];
  return <span className="ai-provider-icon" title={label}><img src={"/providers/" + icon} alt={decorative ? "" : label} /></span>;
}

// A completed save takes precedence over older in-flight provider reads.
export function useAssistantDirectory() {
  const [assistants, setAssistants] = useState<Assistant[]>([]);
  const [failure, setFailure] = useState("");
  const [loading, setLoading] = useState(true);
  const version = useRef(0);
  const changed = useCallback((next: Assistant[]) => {
    version.current++;
    setAssistants(next);
    setFailure("");
    setLoading(false);
  }, []);
  const refresh = useCallback(() => {
    const request = ++version.current;
    void ai.assistants().then(next => {
      if (request === version.current) changed(next);
    }).catch(error => {
      if (request !== version.current) return;
      setFailure(errorMessage(error));
      setLoading(false);
    });
  }, [changed]);
  useEffect(() => {
    refresh();
    const stop = listen("zibblu-assistant-settings", refresh);
    return () => { version.current++; void stop.then(unlisten => unlisten()); };
  }, [refresh]);
  return { assistants, loading, failure, changed, retry: () => { setLoading(true); refresh(); } };
}

type EditOperation = "test" | "save" | "remove";

export function AssistantSettings({ server, assistants, loading, failure, retry, changed, onNotice }: ReturnType<typeof useAssistantDirectory> & {
  server: string; onNotice?: (text: string) => void;
}) {
  const [selected, setSelected] = useState<AiProvider>();
  const [busy, setBusy] = useState<EditOperation>();
  const [quota, setQuota] = useState<PlatformQuota>();
  const terms = useAiTerms();
  const official = hasCatalog(server);
  const existingLocal = assistants.find(entry => !managed(entry.provider));
  const preferred = managedProviders.find(id => familyModels(quota, id).some(m => m.id === quota?.default_model));
  const provider = selected ?? (official
    ? assistants.find(entry => managed(entry.provider))?.provider ?? preferred ?? managedProviders[0]
    : existingLocal?.provider ?? personalProviders[0]);
  const platform = managed(provider);
  const providers: readonly AiProvider[] = platform ? managedProviders : personalProviders;
  const assistant = assistants.find(entry => entry.provider === provider);
  return <>
    <button type="button" className="text-button ai-terms-link" onClick={terms.review}>{aiTermsLabel()}</button>
    <section className="settings-group ai-settings">
      {loading ? <p className="muted" role="status">{t("Loading…", "正在读取…")}</p>
        : failure ? <div className="settings-feedback">
          <p className="inline-error" role="alert">{failure}</p>
          <button type="button" className="button subtle small" onClick={retry}>{actions.retry}</button>
        </div> : <>
        <SegmentedControl<AiProvider> label={t("AI services", "AI 服务")} value={provider} className="ai-provider-tabs"
          onChange={setSelected} disabled={!!busy}
          options={providers.map(id => {
            const configured = assistants.find(entry => entry.provider === id);
            const count = familyModels(quota, id).length;
            const hint = platform
              ? quota ? count ? t(`${count} available`, `${count} 个可用`) : t("Unavailable", "暂不可用") : ""
              : t("Not set", "未设置");
            return {
              value: id, icon: <ProviderLogo provider={id} decorative />,
              label: <>
                <strong>{aiProviders[id].label}</strong>
                {(hint || configured) && <small dir="auto">{configured && (!platform || !quota || count) ? "@" + configured.name : hint}</small>}
              </>,
            };
          })} />
        <AssistantEditor key={provider} provider={provider} quota={quota} setQuota={setQuota} assistant={assistant} busy={busy} setBusy={setBusy}
          requireTerms={showModels => terms.requireAcceptance(undefined, showModels)} saved={(next, removed) => {
            changed(next);
            onNotice?.(removed ? t("Assistant removed", "已移除助理") : actions.saved);
          }} />
        {official && (!platform || existingLocal) && <button type="button" className="text-button assistant-route" disabled={!!busy}
          onClick={() => setSelected(platform
            ? existingLocal?.provider ?? personalProviders[0]
            : assistants.find(entry => managed(entry.provider))?.provider ?? managedProviders[0])}>
          {platform ? t("Personal settings", "个人设置") : t("Back to available models", "返回可用模型")}
        </button>}
      </>}
    </section>
    {terms.dialog}
  </>;
}

function AssistantEditor({ provider, assistant, saved, requireTerms, busy, setBusy, quota, setQuota }: {
  quota?: PlatformQuota; setQuota: (quota?: PlatformQuota) => void;
  provider: AiProvider; assistant?: Assistant; saved: (assistants: Assistant[], removed?: boolean) => void;
  requireTerms: (showModels?: () => void) => Promise<boolean>; busy?: EditOperation; setBusy: (operation?: EditOperation) => void;
}) {
  const platform = managed(provider);
  const options = familyModels(quota, provider);
  const [name, setName] = useState(assistant?.name ?? aiProviders[provider].name);
  const [model, setModel] = useState(assistant?.model ?? familyModel(quota, provider)?.id ?? aiProviders[provider].model);
  const offered = !!familyModel(quota, provider, model) && !!model;
  const [baseUrl, setBaseUrl] = useState(assistant?.base_url ?? "");
  const [models, setModels] = useState<string[]>([]);
  const [connection, setConnection] = useState("");
  const key = useRef<HTMLInputElement>(null);
  const modelList = useId();
  const [failure, setFailure] = useState("");
  const [confirmRemove, setConfirmRemove] = useState(false);
  const cancelRemove = () => { setConfirmRemove(false); setFailure(""); };

  function resetTest() {
    setModels([]);
    setConnection("");
    setFailure("");
  }

  async function test() {
    setBusy("test");
    resetTest();
    try {
      if (!await requireTerms(platform ? () => void test() : undefined)) return;
      if (platform) {
        const live = await ai.quota();
        setQuota(live);
        // Never silently replace a previously selected model when the catalog changes.
        setModel(previous => previous || familyModel(live, provider)?.id || "");
        return;
      }
      const result = await ai.testConnection(provider, baseUrl, key.current?.value.trim() || undefined);
      setModels(result.models);
      setConnection(result.authenticated
        ? result.models.length ? t("Connected", "已连接") : t("Connected. No models returned.", "已连接，未返回模型列表。")
        : t("Server responded. Models unavailable.", "服务有响应，模型列表暂不可用。"));
    } catch (error) {
      if (platform) setQuota(undefined);
      setFailure(errorMessage(error));
    } finally { setBusy(undefined); }
  }

  async function save(event: FormEvent) {
    event.preventDefault();
    if (busy) return;
    setBusy("save");
    setFailure("");
    try {
      if (platform && (!offered || !await requireTerms())) return;
      saved(await ai.saveAssistant(provider, name, model, platform ? "" : baseUrl, platform ? undefined : key.current?.value.trim() || undefined));
      // A failed validation must not turn the next save into a reuse of the old key.
      if (key.current) key.current.value = "";
      resetTest();
    } catch (error) { setFailure(errorMessage(error)); }
    finally { setBusy(undefined); }
  }

  async function remove() {
    setBusy("remove");
    setFailure("");
    try {
      saved(await ai.removeAssistant(provider), true);
      setName(aiProviders[provider].name);
      setModel(familyModel(quota, provider)?.id ?? aiProviders[provider].model);
      setBaseUrl("");
      if (key.current) key.current.value = "";
      setConfirmRemove(false);
      resetTest();
    }
    catch (error) { setFailure(errorMessage(error)); }
    finally { setBusy(undefined); }
  }

  return <form className="ai-settings-form" onSubmit={save} autoComplete="off">
    <fieldset className="ai-editor-fields" disabled={!!busy}>
    {platform && quota && <PlatformQuotaView quota={quota} />}
    <div className="ai-settings-fields">
      <FloatingField label={t("Assistant name", "助理名称")} prefixIcon={<AtSign size={16} />} value={name} onChange={event => setName(event.target.value)} maxLength={32} required />
      {platform ? <Selector value={quota && !offered ? "" : model} aria-label={t("Model", "模型")} disabled={!options.length} required
        onChange={event => setModel(event.target.value)}>
        {!quota && <option value={model}>{assistant?.model_name || t("Select a model", "选择模型")}</option>}
        {quota && !offered && <option disabled value="">{options.length
          ? t("Choose a model again", "请重新选择模型") : t("No models available", "暂无可用模型")}</option>}
        {quota && options.map(entry => <option value={entry.id} key={entry.id}>{modelLabel(entry, quota.default_model)}</option>)}
      </Selector> : <FloatingField label={t("Model", "模型")} value={model} onChange={event => setModel(event.target.value)} maxLength={128} required
        list={models.length ? modelList : undefined} />}
      {models.length > 0 && <datalist id={modelList}>{models.map(id => <option key={id} value={id} />)}</datalist>}
    </div>
    {platform && <ModelCapabilities model={options.find(entry => entry.id === model)} />}
    {!platform && <>
    <FloatingField label={assistant ? t("Replace API key", "更换 API 密钥") : t("API key", "API 密钥")} ref={key} type="password" autoComplete="off" spellCheck={false} maxLength={512} required={!assistant}
        onChange={resetTest} />
    <details className="ai-advanced" open={assistant?.base_url ? true : undefined}>
      <summary>{t("Connection settings", "连接设置")}</summary>
      <FloatingField label={t("Service address", "服务地址")} type="url" value={baseUrl} placeholder={aiProviders[provider].base} maxLength={2048}
        onChange={event => { setBaseUrl(event.target.value); resetTest(); }} />
      <p className="muted">{t("Testing or asking sends the key to this address.", "测试连接或提问时，密钥会发往此地址。")}</p>
    </details>
    </>}
    </fieldset>
    {connection && <p className="muted" role="status">{connection}</p>}
    {!confirmRemove && failure && <p className="inline-error" role="alert">{failure}</p>}
    <div className="ai-settings-actions">
      {assistant && <button className="icon-button ai-remove danger" type="button" disabled={!!busy}
        aria-label={t("Remove assistant", "移除助理")} title={t("Remove assistant", "移除助理")}
        onClick={() => { setFailure(""); setConfirmRemove(true); }}><Trash2 size={18} /></button>}
      {assistant && !platform && <span className="muted"><LockKeyhole size={14} /> {t("Key stored on this device", "密钥已保存在本机")}</span>}
      <button className="button subtle" type="button" disabled={!!busy} onClick={() => void test()}>
        {busy === "test" ? t("Loading…", "读取中…") : platform ? quota ? t("Refresh", "刷新") : t("View models", "查看模型") : t("Test connection", "测试连接")}
      </button>
      <button className="button primary" type="submit" disabled={!!busy || (platform && !offered)}>{busy === "save" ? actions.saving : actions.save}</button>
    </div>
    {confirmRemove && assistant && <Dialog title={t("Remove assistant", "移除助理")} close={cancelRemove} closeDisabled={!!busy}>
      <p>{platform ? t(`Remove @${assistant.name} from this device?`, `从本机移除 @${assistant.name}？`) : t(`Remove @${assistant.name} and its saved API key from this device?`, `从本机移除 @${assistant.name} 及其保存的 API 密钥？`)}</p>
      {failure && <p className="inline-error" role="alert">{failure}</p>}
      <div className="dialog-actions">
        <button className="button subtle" type="button" disabled={!!busy} onClick={cancelRemove}>{actions.cancel}</button>
        <button className="button danger" type="button" disabled={!!busy} onClick={() => void remove()}>
          {busy ? t("Removing…", "正在移除…") : t("Remove assistant", "移除助理")}
        </button>
      </div>
    </Dialog>}
  </form>;
}

const scopes = [
  { kind: "prompt", labels: ["No messages", "不附消息"], Icon: MessageSquare },
  { kind: "selected", labels: ["Select messages", "选择消息"], Icon: ListChecks },
  { kind: "recent", labels: ["Recent", "最近消息"], Icon: Clock3 },
] as const;

export function AiRequest({ view, draft, assistant, prompt, messages, hasMore, loading, older, conversation: _conversation, close, sent, answered }: {
  view: string; draft: string; assistant: Assistant; prompt: string;
  messages: Message[]; hasMore: boolean; loading: boolean; older: () => Promise<void>;
  conversation: string; close: () => void;
  sent?: (result: { id: string; created_at: number }) => void;
  answered?: (reply: AiReply) => void;
}) {
  const [kind, setKind] = useState<AiScope["kind"]>("prompt");
  const [sequences, setSequences] = useState<number[]>([]);
  const [limit, setLimit] = useState(5);
  const [files, setFiles] = useState<AiFile[]>([]);
  const [preview, setPreview] = useState<AiPreview>();
  const [busy, setBusy] = useState<"file" | "send">();
  const [failure, setFailure] = useState("");
  const [previewFailure, setPreviewFailure] = useState("");
  const [preparing, setPreparing] = useState(true);
  const [spent, setSpent] = useState(false);
  const { remarks } = useContext(People);
  const chosenAssistant = preview?.assistant ?? assistant;
  const provider = aiProviders[chosenAssistant.provider].label;
  const selectableMessages = useMemo(
    () => messages.filter(message => message.seq > 0 && !message.recalled && !message.expired && (message.text !== null || message.attachment !== null)),
    [messages],
  );
  const selection = useMemo(() => {
    const scope: AiScope = kind === "selected" ? { kind, sequences }
      : kind === "recent" ? { kind, limit } : { kind };
    return { provider: assistant.provider, prompt, scope, files: files.map(file => file.id) };
  }, [assistant.provider, prompt, kind, sequences, limit, files]);

  useEffect(() => {
    if (spent) return;
    let current = true;
    setPreview(undefined);
    setPreviewFailure("");
    const ready = kind !== "selected" || selection.scope.kind === "selected" && selection.scope.sequences.length > 0;
    setPreparing(ready);
    if (!ready) return;
    const timer = window.setTimeout(() => {
      void ai.prepare(view, draft, selection)
        .then(value => { if (current) setPreview(value); })
        .catch(error => { if (current) setPreviewFailure(errorMessage(error)); })
        .finally(() => { if (current) setPreparing(false); });
    }, 150);
    return () => { current = false; window.clearTimeout(timer); };
  }, [view, draft, kind, selection, spent]);

  async function pick() {
    setBusy("file");
    setFailure("");
    try {
      const file = await ai.pickFile(view, draft);
      if (file) setFiles(current => [...current, file]);
    } catch (error) { setFailure(errorMessage(error)); }
    finally { setBusy(undefined); }
  }

  async function remove(file: AiFile) {
    setBusy("file");
    setFailure("");
    try {
      await ai.removeFile(view, draft, file.id);
      setFiles(current => current.filter(item => item.id !== file.id));
    } catch (error) { setFailure(errorMessage(error)); }
    finally { setBusy(undefined); }
  }

  async function send() {
    if (!preview || preparing || spent) return;
    setBusy("send");
    setSpent(true);
    setFailure("");
    try {
      const result = await ai.send(view, draft, preview.id);
      sent?.(result);
      void answered;
      close();
    } catch (error) {
      setFailure(errorMessage(error) + t(" Ask again to retry.", " 请重新提问。"));
    } finally {
      setBusy(undefined);
    }
  }

  const disabled = !!busy || spent;
  function updateSelection(change: () => void) {
    setPreview(undefined);
    setPreparing(true);
    setFailure("");
    change();
  }

  return <Dialog className="ai-request" title={t(`Ask @${assistant.name}`, `向 @${assistant.name} 提问`)} mobilePage closeDisabled={!!busy} close={close}>
    <div className="ai-destination">
      <ProviderLogo provider={chosenAssistant.provider} decorative />
      <div className="ai-destination-info">
        <div className="ai-destination-title">
          <strong>{provider}</strong>
          {(!managed(chosenAssistant.provider) || chosenAssistant.model_name) &&
            <span className="ai-model-tag">{chosenAssistant.model_name ?? chosenAssistant.model}</span>}
        </div>
        {managed(chosenAssistant.provider) ? <small>{t("Only you can see the reply", "回复仅你可见")}</small> :
          <small title={preview?.endpoint ?? chosenAssistant.base_url ?? aiProviders[chosenAssistant.provider].base}>
          {t("Send to", "发送至")} {preview?.endpoint ?? chosenAssistant.base_url ?? aiProviders[chosenAssistant.provider].base}
        </small>}
      </div>
    </div>
      <div className="ai-section">
        <SegmentedControl
          label={t("Message context", "消息范围")}
          value={kind}
          disabled={disabled}
          onChange={value => updateSelection(() => setKind(value))}
          options={scopes.map(({ kind: value, labels, Icon }) => ({
            value,
            label: t(labels[0], labels[1]),
            icon: <Icon size={15} />,
          }))}
        />
        {kind === "recent" && <label className="ai-recent">{t("Include the latest", "包含最近")}{" "}<Selector value={limit} onChange={event => updateSelection(() => setLimit(Number(event.target.value)))} disabled={disabled}>
            {[5, 10, 20, 40, 60].map(count => <option key={count} value={count}>{t(`${count} messages`, `${count} 条消息`)}</option>)}
          </Selector>
        </label>}
        {kind === "selected" && <div className="ai-pick-messages">
          <p className="muted">{t(`${sequences.length} of ${MAX_MESSAGES} selected`, `已选 ${sequences.length} / ${MAX_MESSAGES} 条`)}</p>
          <div className="ai-message-options">
            {selectableMessages.map(message => {
              const checked = sequences.includes(message.seq);
              const att = message.attachment;
              return <Choice key={message.seq} className="ai-message-option" checked={checked}
                disabled={disabled || (!checked && sequences.length >= MAX_MESSAGES)}
                onChange={() => updateSelection(() => setSequences(current => checked ? current.filter(seq => seq !== message.seq) : [...current, message.seq]))}>
                <span>
                  <strong>{displayName(message.sender, remarks)}</strong>
                  {message.text && <span>{message.text}</span>}
                  {att && <span className="ai-message-attachment">
                    <Paperclip size={13} aria-hidden="true" />
                    <FileLabel name={att.name} />
                    <small>{attachmentTypeDisplay(att)} · {decimalSize(att.size)}</small>
                  </span>}
                </span>
              </Choice>;
            })}
            {selectableMessages.length === 0 && <p className="muted">{t("No messages to select.", "没有可选消息。")}</p>}
            {hasMore && <button className="button subtle" type="button" disabled={loading || disabled}
              onClick={() => void older()}>{loading ? t("Loading…", "正在加载…") : t("Load older messages", "加载更早的消息")}</button>}
          </div>
        </div>}
      </div>
      <div className="ai-section">
        <div className="ai-section-line">
          <small className="muted">{t("Up to 3 UTF-8 files · 32 KiB each", "最多添加 3 个 UTF-8 文件，每个不超过 32 KiB")}</small>
          <button type="button" className="button subtle" onClick={() => void pick()} disabled={disabled || files.length >= MAX_FILES}>
            <Paperclip size={15} />{t("Add text file", "添加文本文件")}</button>
        </div>
        {files.length > 0 ? <ul className="ai-file-chips">
          {files.map(file => <li key={file.id}><FileText size={15} /><FileLabel name={file.name} />
            <small>{bytes(file.bytes)}</small>
            <button className="icon-button" type="button" disabled={disabled} aria-label={t("Remove", "移除") + " " + file.name}
              onClick={() => void remove(file)}><X size={14} /></button>
          </li>)}
        </ul> : null}
      </div>
      {preview && <div className="ai-snapshot" aria-label={t(`Content sent to ${provider}`, `将发送给 ${provider} 的内容`)}>
        <details open>
          <summary><MessageSquare size={15} />{t("Prompt", "问题")}</summary>
          <p>{preview.snapshot.prompt}</p>
        </details>
        {preview.snapshot.messages.length > 0 && <details open>
          <summary><ListChecks size={15} />{t("Messages", "消息")}{" "}<span>{preview.snapshot.messages.length}</span></summary>
          {preview.snapshot.messages.map((message, index) => <div className="ai-excerpt" key={index}>
            <strong>@{message.sender}</strong>
            {message.text && <p>{message.text}</p>}
            {message.attachment && <p className="ai-excerpt-attachment"><Paperclip size={12} aria-hidden="true" /> {message.attachment}</p>}
          </div>)}
        </details>}
        {preview.snapshot.attachments.length > 0 && <details open>
          <summary><Paperclip size={15} /> {t("Attachments to send", "随问题发送的附件")} <span>{preview.snapshot.attachments.length}</span></summary>
          <ul className="ai-attachment-disclosure">
            {preview.snapshot.attachments.map(att => <li key={`${att.seq}-${att.id}`}>
              <FileLabel name={att.name} />
              <span className="ai-attachment-meta">
                <span>{att.file_type}</span>
                <span>{decimalSize(att.size)}</span>
                <span className={att.cached ? "ai-cache-badge cached" : "ai-cache-badge"}>
                  {att.cached ? t("On this device", "已下载") : t("Downloads on send", "发送时下载")}
                </span>
              </span>
            </li>)}
          </ul>
        </details>}
        {preview.snapshot.files.map((file, index) => <details key={index}>
          <summary><FileText size={15} /> <FileLabel name={file.name} /></summary>
          <p>{file.text}</p>
        </details>)}
      </div>}
      {!preview && preparing && <p className="muted" role="status">{t("Preparing content preview…", "正在准备内容预览…")}</p>}
      <div className="ai-request-footer">
        <p className="ai-visibility-note"><LockKeyhole size={14} />{t("Read only, just this once. Only you see the reply.", "仅本次可读，回复仅自己可见。")}</p>
        {(failure || previewFailure) && <p className="inline-error" role="alert">{failure || previewFailure}</p>}
        <div className="dialog-actions">
          <button className="button subtle" onClick={close} disabled={!!busy}>{spent ? t("Close", "关闭") : t("Cancel", "取消")}</button>
          <button className="button primary" disabled={disabled || preparing || !preview}
            onClick={() => void send()}>{busy === "send" ? t("Sending…", "发送中…") : t(`Send to ${provider}`, `发送给 ${provider}`)} <Send size={16} /></button>
        </div>
      </div>
  </Dialog>;
}

export const builtinAssistantName = (remark?: string) => remark || t("Zibblu Assistant", "Zibblu 助手");

export function useBuiltinRemark(server?: string, account?: string) {
  const key = server && account ? "zibblu-assistant-remark/" + JSON.stringify([server, account]) : undefined;
  const [saved, setSaved] = useState(() => ({ key, remark: key ? localStorage.getItem(key) ?? "" : "" }));
  useEffect(() => {
    if (!key) return;
    const load = () => setSaved({ key, remark: localStorage.getItem(key) ?? "" });
    const onStorage = (event: StorageEvent) => { if (event.key === key || event.key === null) load(); };
    load();
    window.addEventListener("storage", onStorage);
    return () => window.removeEventListener("storage", onStorage);
  }, [key]);
  return [saved.key === key ? saved.remark : "", (remark: string) => {
    if (!key) return;
    if (remark) localStorage.setItem(key, remark);
    else localStorage.removeItem(key);
    setSaved({ key, remark });
  }] as const;
}

export function selectedText(anchor: HTMLElement) {
  const selection = window.getSelection();
  if (selection && !selection.isCollapsed && selection.rangeCount && selection.getRangeAt(0).intersectsNode(anchor)) {
    return selection.toString();
  }
}

export function useAiMessageMenu(failed: (error: unknown) => void) {
  const menu = useRowMenu<HTMLDivElement>();
  return (text: string | undefined, remove: () => void, share?: () => void) => menu(anchor => {
    const copy = selectedText(anchor) || text;
    return [
      ...(copy ? [{ label: t("Copy", "复制"), icon: <Copy size={15} />,
        action: () => void copyText(copy).catch(failed) }] : []),
      ...(share ? [{ label: t("Share reply", "分享回复"), action: share }] : []),
      { label: t("Delete", "删除"), icon: <Trash2 size={15} />, danger: true, action: remove },
    ];
  });
}

export function AiSources({ sources, hidden, recalled, open, failed }: {
  hidden: ReadonlySet<number>; recalled: ReadonlySet<number>;
  sources: AiSource[]; open: (number: number) => void; failed: (error: unknown) => void;
}) {
  const menu = useRowMenu<HTMLSpanElement>();
  const visible = sources.filter(source => !hidden.has(source.seq) && !recalled.has(source.seq));
  if (!visible.length) return null;
  return <ul className="ai-sources" aria-label={t("Sources", "来源")}>
    {visible.map(source => {
      const time = new Date(source.created_at);
      const title = new Intl.DateTimeFormat(appLanguage(), {
        year: "numeric", month: "numeric", day: "numeric", hour: "2-digit", minute: "2-digit",
        second: "2-digit", timeZoneName: "longOffset",
      }).format(time);
      return <li key={source.number}><span role="link" tabIndex={0} className="text-button ai-source-link"
        {...menu(anchor => {
          const copy = selectedText(anchor) || anchor.textContent || "";
          return [{
            label: t("Copy", "复制"), icon: <Copy size={15} />,
            action: () => void copyText(copy).catch(failed),
          }];
        })}
        onClick={event => { if (!selectedText(event.currentTarget)) open(source.number); }}
        onKeyDown={event => { if (event.key === "Enter") { event.preventDefault(); open(source.number); } }}>
        [{source.number}] {source.label} <ChatTime value={source.created_at} detail={title} />
      </span></li>;
    })}
  </ul>;
}

export function AiPromptBubble({ prompt, assistantName, sender, menu, builtin = false }: {
  prompt: AiPrompt; assistantName?: string; sender: User; builtin?: boolean; menu?: React.HTMLAttributes<HTMLDivElement>;
}) {
  const target = `@${assistantName || aiProviders[prompt.provider].label}`;
  return <div className="message-row mine ai-prompt-row" tabIndex={menu ? 0 : -1} aria-haspopup={menu ? "menu" : undefined} {...menu}>
    <div className="message-body">
      <div className="message-content">
        <div className="bubble ai-prompt-bubble">
          {!builtin && <><bdi className="ai-prompt-target" title={target}>{target}</bdi>{" "}</>}
          <span>{prompt.prompt_text}</span>
        </div>
      </div>
      {!builtin && <div className="message-meta ai-prompt-meta">
        <small className="ai-only-you-badge">
          <LockKeyhole size={12} aria-hidden="true" />
          <span>{t("Only visible to you", "仅自己可见")}</span>
        </small>
      </div>}
    </div>
    <span className="message-avatar"><PersonAvatar user={sender} /></span>
  </div>;
}

export function AiJobBubble({ job, onCancel, onDismiss, menu }: {
  job: AiJob; onCancel: (jobId: string) => void; onDismiss?: (jobId: string) => void; menu?: React.HTMLAttributes<HTMLDivElement>;
}) {
  const [busy, setBusy] = useState(false);
  const [accessError, setAccessError] = useState("");
  async function answerAccess(accept: boolean) {
    if (!job.access || busy) return;
    setBusy(true);
    setAccessError("");
    try { await ai.answerAccess(job.id, job.access.id, accept); }
    catch (error) { setAccessError(errorMessage(error)); }
    finally { setBusy(false); }
  }
  const phaseLabel = job.phase === "web_searching" ? t("Searching the web…", "正在搜索网页…")
    : job.phase === "searching" ? t("Searching messages…", "正在搜索消息…")
    : job.phase === "downloading" ? t("Downloading attachment…", "正在下载附件…")
    : job.phase === "preparing" ? t("Analyzing attachment…", "正在分析附件…")
    : t("Generating reply…", "正在生成回复…");
  const failed = job.phase === "failed";
  const progressLabel = job.phase === "downloading" && job.progress
    ? `${decimalSize(job.progress[0])} / ${decimalSize(job.progress[1])}`
    : job.phase === "generating" && job.status_text
      ? t(`Chunk ${job.status_text}`, `分块 ${job.status_text}`)
      : undefined;

  return <div className="message-row ai-job-row" tabIndex={menu ? 0 : -1} aria-haspopup={menu ? "menu" : undefined} {...menu}>
    <ProviderLogo provider={job.provider} />
    <div className="message-body">
      <div className="message-content">
        {failed ? <div className="bubble ai-job-bubble ai-job-failed" role="alert">
          <CircleAlert className="ai-job-error-icon" size={16} aria-hidden="true" />
          <div className="ai-job-copy">
            <strong>{t("AI request failed", "AI 生成失败")}</strong>
            <span className="ai-job-error-text">{job.error ? errorMessage(job.error) : t("No reply received.", "未收到回复。")}</span>
          </div>
          {onDismiss && <button type="button" className="icon-button ai-job-cancel"
            aria-label={t("Dismiss failed AI status", "关闭失败提示")} title={t("Dismiss", "关闭")}
            onClick={() => onDismiss(job.id)}><X size={15} /></button>}
        </div> : job.access ? <div className="bubble ai-access-card">
          <strong>{t(`Allow access to “${job.access.name}”?`, `允许读取「${job.access.name}」的聊天记录？`)}</strong>
          <p>{t("The assistant may send related messages and attachments from that chat to ", "助手可能将这段聊天中的相关消息和附件发送至 ")}
            <bdi>{managed(job.provider) ? aiProviders[job.provider].label : job.access.endpoint}</bdi>{t(".", "。")}</p>
          <small>{t("Read only, just this once. Only you see this prompt.", "仅本次可读，只有你能看到此提示。")}</small>
          {accessError && <p className="inline-error" role="alert">{accessError}</p>}
          <div className="dialog-actions">
            <button type="button" className="button subtle" onClick={() => onCancel(job.id)}>{t("Cancel task", "取消任务")}</button>
            <button type="button" className="button subtle" disabled={busy} onClick={() => void answerAccess(false)}>{t("Deny access", "拒绝读取")}</button>
            <button type="button" className="button primary" disabled={busy} onClick={() => void answerAccess(true)}>{t("Allow this time", "仅允许本次")}</button>
          </div>
        </div> : <div className="bubble ai-job-bubble">
          <span className="ai-dot-spinner" aria-hidden="true">
            <i /><i /><i /><i /><i /><i /><i /><i />
          </span>
          <div className="ai-job-copy" role="status" aria-live="polite">
            <span className="ai-job-primary">{phaseLabel}</span>
            {progressLabel && <small className="ai-job-progress">{progressLabel}</small>}
          </div>
          <button type="button" className="icon-button ai-job-cancel"
            aria-label={t("Cancel AI generation", "取消生成")} title={t("Cancel", "取消")}
            onClick={() => onCancel(job.id)}><X size={15} /></button>
        </div>}
      </div>
    </div>
  </div>;
}

export function ShareAiReply({ reply, members, close, published, destinations = [], own }: {
  reply: AiReply; members: User[]; close: () => void; published: () => Promise<void>;
  destinations?: Conversation[]; own?: string;
}) {
  const { remarks } = useContext(People);
  const builtin = reply.conversation_id === builtinAssistantId;
  const [target, setTarget] = useState("");
  const nonce = useRef(builtin ? crypto.randomUUID() : reply.id);
  const targetMembers = builtin
    ? destinations.find(chat => chat.id === target)?.members.filter(member => member.id !== own) ?? []
    : members;
  const [readers, setReaders] = useState<string[]>([]);
  const [posting, setPosting] = useState(false);
  const [failure, setFailure] = useState("");
  const lockedReaders = useRef<string[] | undefined>(undefined);
  const shareText = reply.text;
  const tooLong = new TextEncoder().encode(shareText.trim()).length > 24 * 1024;
  const memberIds = new Set(targetMembers.map(user => user.id));
  const changed = readers.some(id => !memberIds.has(id));
  const canShare = !posting && !changed && !tooLong && readers.length > 0;

  async function post() {
    if (!canShare) return;
    setPosting(true);
    setFailure("");
    try {
      lockedReaders.current ??= readers;
      await api.publishAiReply(builtin ? target : reply.conversation_id, {
        nonce: nonce.current, provider: reply.provider, text: shareText, created_at: reply.created_at, readers: lockedReaders.current,
      }, builtin ? reply.id : undefined);
      await published();
    } catch (error) { setFailure(errorMessage(error)); }
    finally { setPosting(false); }
  }

  if (builtin && !destinations.length) return <Dialog title={t("Share reply", "分享回复")} mobilePage close={close}>
    <p className="muted" role="status">{t("No ordinary chats available.", "暂无可以分享的普通会话。")}</p>
  </Dialog>;
  return <Dialog className="ai-share-dialog" title={t("Share reply", "分享回复")} mobilePage closeDisabled={posting} close={close}>
    <details className="ai-share-preview" open={!!reply.sources?.length}>
      <summary title={t("Show or hide the full reply", "展开或收起完整回复")}>
        <ProviderLogo provider={reply.provider} />
        <span className="ai-share-excerpt" dir="auto">{messageSummary(shareText, reply) || t("Preview reply", "预览回复")}</span>
        <span className="ai-share-full-label">{t("Full reply", "完整回复")}</span>
        <ChevronRight size={16} aria-hidden />
      </summary>
      <RichMessage text={shareText} cacheKey={reply} />
    </details>
    {!!reply.sources?.length && <p className="muted">{t(
      "The reply may include other chats. Sources are only visible to people with access.",
      "回复可能包含其他聊天内容。来源仅对有权限的人可见。",
    )}</p>}
    {builtin && <label className="ai-share-target">{t("Conversation", "会话")} <Selector value={target} disabled={posting || !!lockedReaders.current}
      onChange={event => { setTarget(event.currentTarget.value); setReaders([]); }}>
      <option value="">{t("Choose a conversation", "选择会话")}</option>
      {destinations.map(chat => <option key={chat.id} value={chat.id}>{chatName(chat, own!, remarks)}</option>)}
    </Selector></label>}
    {(!builtin || target) && <fieldset className="dialog-contacts" disabled={posting || !!lockedReaders.current}>
      <legend>{t("Chat members", "会话成员")}{!!readers.length && !changed && <span role="status">
        {t(`${readers.length} selected`, `已选 ${readers.length} 人`)}
      </span>}</legend>
      {targetMembers.map(user => <Choice key={user.id} checked={readers.includes(user.id)} onChange={event => {
          setReaders(event.target.checked ? [...readers, user.id] : readers.filter(id => id !== user.id));
        }}>
        <PersonAvatar user={user} /><span>{displayName(user, remarks)}</span>
      </Choice>)}
    </fieldset>}
    {changed ? <p className="inline-error" role="alert">{lockedReaders.current
      ? t("Membership changed. Check the conversation before trying again.", "成员已变动，请先检查会话中的分享结果。")
      : <>{t("A selected member has left.", "所选成员已离开会话。")}{" "}
          <button className="text-button" onClick={() => setReaders([])}>{t("Choose again", "重新选择")}</button></>}
    </p> : <p className="ai-visibility-note"><LockKeyhole size={13} aria-hidden />
      {t("In this chat, only you and the selected members will see the reply.", "在会话中，仅你和选中的成员可见。")}</p>}
    {tooLong && <p className="inline-error" role="alert">{t("Replies up to 24 KiB can be shared.", "最多可分享 24 KiB 的回复。")}</p>}
    {failure && <p className="inline-error" role="alert">{failure}</p>}
    <div className="dialog-actions">
      <button type="button" className="button subtle" disabled={posting} onClick={close}>{actions.cancel}</button>
      <button type="button" className="button primary" disabled={!canShare}
        onClick={() => void post()}>{posting ? t("Sharing…", "分享中…") : t("Share reply", "分享回复")}</button>
    </div>
  </Dialog>;
}

export function AssistantMenu({ id, assistants, active, choose, settings }: {
  id: string; assistants: Assistant[]; active: number; choose: (assistant: Assistant) => void; settings: () => void;
}) {
  return <div className="ai-mention-menu">
    <div className="ai-menu-title">{t("AI assistants", "AI 助理")}</div>
    <div id={id} role="listbox" aria-label={t("AI assistants", "AI 助理")}>
      {assistants.map((assistant, index) => <button className="ai-mention-option" id={id + "-" + index}
        key={assistant.provider} type="button" role="option" aria-selected={active === index}
        onClick={() => choose(assistant)}>
        <ProviderLogo provider={assistant.provider} decorative />
        <span><strong>@{assistant.name}</strong><small>{aiProviders[assistant.provider].label}{managed(assistant.provider) ? (assistant.model_name ? " · " + assistant.model_name : "") : " · " + assistant.model + t(" · Personal", " · 个人")}</small></span>
      </button>)}
    </div>
    {assistants.length === 0 && <button className="ai-mention-option" type="button" onClick={settings}>
      <Bot size={17} /><span>{t("Manage assistants", "管理 AI 助理")}</span><ChevronRight size={15} />
    </button>}
  </div>;
}
