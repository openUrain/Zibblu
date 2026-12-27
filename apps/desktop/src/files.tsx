import { useRowMenu } from "./context-menu";
import { FloatingField } from "./floating-field";
import { ArrowDown, ArrowUp, Check, CircleAlert, Clock, Download, FolderOpen, LoaderCircle, Pause, Play, RotateCcw, Search, Share, Trash2, Upload, X } from "./icons";
import { useCallback, useContext, useEffect, useId, useRef, useState } from "react";
import type { ChangeEvent } from "react";
import { api, errorMessage, fileExpired } from "./api";
import type { Attachment, FileFilter, Message, Transfer } from "./api";
import { mediaKind, readAttachmentPage } from "./attachment-media";
import { Blank, People, PersonAvatar, ServerClockOffset, ChatTime, displayName, usePage } from "./common";
import { android, desktop, mobile } from "./platform";
import { actions, t } from "./locale";
import { WorkspaceSearchField } from "./workspace-search";
import { Selector } from "./selector";
import { canViewFile, decimalSize, fileMark, splitFileName } from "./file-labels";

export function FileIcon({ file }: { file: Pick<Attachment, "kind" | "name"> }) {
  const media = mediaKind(file);
  const [tone, mark] = file.kind === "folder" ? ["folder", ""] : media ? [media, ""] : fileMark(file.name);
  return <span className="file-icon" data-tone={tone} aria-hidden="true">
    <svg viewBox="0 0 36 44" fill="none">
      {tone === "folder" ? <>
        <path fill="currentColor" d="M1 11q0-4 4-4h8l4 4h14q4 0 4 4v19H1Z" />
        <path fill="#fff" opacity=".65" d="M4 14h28v14H4z" />
        <rect y="17" width="36" height="20" rx="4" fill="currentColor" />
      </> : <>
        <path fill="currentColor" d="M6 1h17l12 12v25q0 5-5 5H6q-5 0-5-5V6q0-5 5-5Z" />
        <path fill="#000" opacity=".1" d="m24 12 11 11V13Z" />
        <path fill="#fff" opacity=".52" d="M23 1v8q0 4 4 4h8Z" />
        {mark ? <text x="18" y={mark.length > 1 ? 31 : 33} fill="white" textAnchor="middle"
          fontSize={mark.length > 1 ? 12 : 20} fontWeight="750">{mark}</text>
          : <g stroke="white" strokeWidth="2.1" strokeLinecap="round" strokeLinejoin="round">
            <path d={tone === "code" ? "m12 21-5 5 5 5m12-10 5 5-5 5m-4-13-4 16"
              : tone === "image" ? "M8 31 15 21l5 7 3-4 5 7Zm17-13a1.5 1.5 0 1 1-3 0 1.5 1.5 0 1 1 3 0"
              : tone === "video" ? "M13 18v15l13-7.5Z"
              : tone === "audio" ? "M15 30V20l10-3v11m-10 2a3 2.5 0 1 1-6 0 3 2.5 0 0 1 6 0m10-2a3 2.5 0 1 1-6 0 3 2.5 0 0 1 6 0"
              : tone === "archive" ? "M13 2h3m0 4h3m-6 4h3m0 4h3m-6 4h3m-3 5h6l1 8h-8Z"
              : "M9 20h18M9 26h18M9 32h10"} />
          </g>}
      </>}
    </svg>
  </span>;
}

export function FileName({ name }: { name: string }) {
  const [stem, extension] = splitFileName(name);
  return <span className="file-name" title={name} dir="ltr">
    <strong dir="auto">{stem}</strong>{extension && <strong>{extension}</strong>}
  </span>;
}

function useFileAction(message: Message, transfer: Transfer | undefined, expired: boolean, onChanged: () => void) {
  const file = message.attachment!;
  const [opening, setOpening] = useState(false);
  const [error, setError] = useState("");
  const pending = !!transfer && transfer.status !== "complete";
  const local = !!message.local_file;
  useEffect(() => setError(""), [file.id, local]);
  const saveOnly = desktop && !canViewFile(file.name);
  const enabled = (!pending || (local && !saveOnly)) && !expired && message.seq > 0;
  const label = saveOnly ? t("Save as", "另存为") : local ? t("Open", "打开") : t("Download", "下载");
  async function activate() {
    if (opening || !enabled) return;
    setOpening(true);
    setError("");
    try {
      if (!await api.openSaved(file.id)) onChanged();
    } catch (e) { setError(errorMessage(e)); }
    finally { setOpening(false); }
  }
  return { activate, label, error, clearError: () => setError(""), opening, local, saveOnly, pending, expired, enabled };
}

export function SharedFile({ message, transfer, onChanged, upload, expired }: {
  message: Message; transfer?: Transfer; onChanged: () => void; expired: boolean; upload?: Transfer;
}) {
  const file = message.attachment!;
  const job = upload ?? transfer;
  const action = useFileAction(message, job, expired, onChanged);
  const { enabled } = action;
  const tag = action.pending ? null : expired ? t("Expired", "已过期") : action.saveOnly ? action.label
    : action.local ? t("Downloaded", "已下载") : t("Not downloaded", "未下载");
  return <article className="shared-file chat-file-card" data-attachment={file.id}>
    <button type="button" className="file-main" aria-disabled={!enabled || action.opening} aria-busy={action.opening}
      title={enabled ? (action.saveOnly ? undefined : action.label) : file.name} onClick={enabled ? action.activate : undefined}
      aria-label={enabled ? `${action.label} ${file.name} · ${decimalSize(file.size)}` : file.name}>
      <span className="file-info">
        <FileName name={file.name} />
        <small>{decimalSize(file.size)}{tag && <span className={expired ? "danger" : ""}> · {tag}</span>}</small>
      </span>
      <FileIcon file={file} />
    </button>
    {transfer && !upload && action.pending && <TransferProgress transfer={transfer} compact onChanged={onChanged} />}
    {expired && <span className="sr-only" role="status">{t("File expired. Ask the sender to resend it.", "文件已过期，请联系发送者重发。")}</span>}
    {action.error && <p className="inline-error" role="alert">{action.error}</p>}
  </article>;
}

// One command per file menu. The folder button lives on the card.
export function saveFileItem(action: () => void, disabled = false) {
  return { label: t("Save as", "另存为"), icon: <Download size={16} />, action, disabled };
}

export function useAttachmentActions(onChanged: () => void | Promise<void>) {
  const [running, setRunning] = useState<"save" | "reveal">();
  const [failure, setFailure] = useState("");
  const clearFailure = useCallback(() => setFailure(""), []);

  async function run(id: string, action: "save" | "reveal") {
    if (running) return;
    setRunning(action);
    clearFailure();
    try {
      if (action === "reveal") await api.revealSaved(id);
      else if (await api.save(id)) {
        await onChanged();
        return true;
      }
    } catch (error) {
      setFailure(errorMessage(error));
      if (action === "reveal") await onChanged();
    } finally { setRunning(undefined); }
  }

  return {
    save: (id: string) => run(id, "save"), reveal: (id: string) => run(id, "reveal"),
    saving: running === "save", revealing: running === "reveal", failure, clearFailure,
  };
}

export function AttachmentDownload({ file, transfer, onChanged, hideSave = false, ready = false }: {
  file: Attachment; transfer?: Transfer; onChanged: () => void; hideSave?: boolean; ready?: boolean;
}) {
  const { save, saving, failure } = useAttachmentActions(onChanged);
  const [exporting, setExporting] = useState(false);
  const [exportError, setExportError] = useState("");
  const share = mobile && (ready || transfer?.status === "complete");
  const action = mobile ? (share ? t("Share", "分享") : t("Download", "下载"))
    : t("Save as", "另存为");
  const label = saving ? actions.saving : failure ? actions.retry : action;
  async function exportFile() {
    setExporting(true);
    setExportError("");
    try { await api.exportSavedAttachment(file.id); }
    catch (error) { setExportError(errorMessage(error)); }
    finally { setExporting(false); }
  }
  return <div className="attachment-download">
    {(!transfer || transfer.status === "complete") && (!hideSave || transfer) && <div className="file-download-actions">
      {transfer && !mobile && <span className="verified" role="status"><Check size={14} /> {transfer.saving_as ? actions.saved : t("Downloaded", "已下载")}</span>}
      {!hideSave && <button type="button" title={label} className="icon-button" onClick={() => void save(file.id)} disabled={saving || exporting} aria-label={`${label} ${file.name}`}>
        {share ? <Share size={19} /> : <Download size={19} />}
      </button>}
      {android && share && !hideSave && <button type="button" className="icon-button" disabled={saving || exporting} onClick={() => void exportFile()}
        aria-label={t("Save as", "另存为") + " " + file.name} title={t("Save as", "另存为")}>
        {exporting ? <LoaderCircle size={18} className="preview-spinner" /> : <FolderOpen size={19} />}
      </button>}
    </div>}
    {transfer && transfer.status !== "complete" &&
      <TransferProgress transfer={transfer} onChanged={onChanged} chooseNew={mobile ? undefined : () => void save(file.id)} choosing={saving} />}
    {failure && <p className="inline-error" role="alert">{failure}</p>}
    {exportError && <p className="inline-error" role="alert">{exportError}</p>}
  </div>;
}

function LibraryError({ error, id, grid }: { error?: string | null; id: string; grid?: boolean }) {
  if (!error) return null;
  return <span className="library-error" id={id} role="alert" title={grid ? error : undefined}
    tabIndex={grid ? 0 : undefined} onKeyDown={grid ? event => {
      if (event.key === "Escape") {
        event.stopPropagation();
        event.currentTarget.closest(".library-file")?.querySelector<HTMLButtonElement>(".file-main")?.focus();
      }
    } : undefined}>
    <CircleAlert size={16} aria-hidden />{grid ? <span>{error}</span> : error}
  </span>;
}

export function transferPercent({ attachment, received, status }: Transfer) {
  return attachment.size > 0 ? Math.floor(received * 100 / attachment.size) : status === "complete" ? 100 : 0;
}

function UploadProgress({ transfer, compact = false }: { transfer: Transfer; compact?: boolean }) {
  const status = transfer.status === "complete" ? t("Shared", "已发送")
    : transfer.status === "expired" ? t("Expired", "已过期")
      : transfer.status === "failed" ? t("Upload failed", "上传失败")
        : transfer.status === "running" ? t("Uploading", "上传中")
          : transfer.status === "queued" ? t("Waiting", "等待中")
            : t("Waiting to upload", "待上传");
  const showProgress = transfer.status !== "complete" && transfer.attachment.size > 0
    && (transfer.status === "running" || transfer.received > 0);
  const percentage = transferPercent(transfer);
  return <div className={compact ? "library-progress" : "transfer-progress"}>
    <span role="status" className={transfer.status === "failed" || transfer.status === "expired" ? "danger" : ""}>
      {status}{showProgress && ` · ${percentage}%`}
    </span>
    {showProgress && <progress max={100} value={percentage} aria-label={status + " " + transfer.attachment.name} />}
  </div>;
}

function TransferProgress({ transfer, onChanged, chooseNew, choosing, compact = false, pickerError, gridErrorId }: {
  transfer: Transfer; onChanged: () => void; chooseNew?: () => void; choosing?: boolean; compact?: boolean; pickerError?: string;
  gridErrorId?: string;
}) {
  const localErrorId = useId();
  const errorId = gridErrorId ?? localErrorId;
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState("");
  const running = transfer.status === "running";
  const queued = transfer.status === "queued";
  const failed = transfer.status === "failed";
  const expired = transfer.status === "expired";
  const complete = transfer.status === "complete";
  const total = transfer.attachment.size;
  const percentage = transferPercent(transfer);

  async function action(name: "pause" | "resume" | "discard") {
    setBusy(true);
    setFailure("");
    try { await api.transferAction(name, transfer); onChanged(); }
    catch (error) { setFailure(errorMessage(error)); }
    finally { setBusy(false); }
  }

  const pause = running || queued;
  const recovery = failed ? actions.retry : t("Resume", "继续");
  const error = pickerError || failure || (transfer.error ? errorMessage(transfer.error) : "");
  if (transfer.direction === "upload") {
    const canRetryUpload = failed || transfer.status === "paused";
    const cancelUpload = t("Cancel upload", "取消上传");
    const RetryIcon = failed ? RotateCcw : Upload;
    if (compact) {
      return <div className="library-transfer">
        <UploadProgress transfer={transfer} compact />
        <LibraryError error={error} id={errorId} grid={!!gridErrorId} />
        {!complete && <button className="icon-button danger library-discard" type="button" disabled={busy}
          title={cancelUpload} aria-label={cancelUpload + " " + transfer.attachment.name}
          onClick={() => void action("discard")}><X size={16} /></button>}
        {canRetryUpload && <button className="icon-button library-transfer-action" type="button" disabled={busy}
          aria-label={recovery + " " + transfer.attachment.name} aria-describedby={error ? errorId : undefined} title={recovery}
          onClick={() => void action("resume")}>
          <RetryIcon size={16} />
        </button>}
      </div>;
    }
    return <div className="transfer-upload">
      <UploadProgress transfer={transfer} />
      {!complete && <>
        {error && <p className="inline-error" role="alert">{error}</p>}
        <div className="transfer-buttons">
          {canRetryUpload && <button className="icon-button" aria-label={recovery} title={recovery} onClick={() => void action("resume")} disabled={busy}>
            <RetryIcon size={17} />
          </button>}
          <button className="icon-button danger" aria-label={cancelUpload + " " + transfer.attachment.name}
            title={cancelUpload} onClick={() => void action("discard")} disabled={busy}><X size={16} /></button>
        </div>
      </>}
    </div>;
  }
  const status = complete ? actions.saved : expired ? t("Expired", "已过期") : failed ? t("Failed", "失败")
    : queued ? t("Waiting", "等待中") : running
      ? percentage === 100 ? t("Checking file", "检查中") : transfer.saving_as ? t("Saving", "保存中") : t("Downloading", "下载中")
      : t("Paused", "已暂停");
  const discard = transfer.saving_as ? t("Cancel Save As", "取消另存为") : t("Delete partial download", "删除未下载完的文件");
  if (compact) {
    const actionLabel = pause ? t("Pause", "暂停") : recovery;
    return <div className="library-transfer">
      <div className="library-progress">
        <span role="status" className={failed || expired ? "danger" : ""}>
          {status} {percentage}%
        </span>
        <progress max={100} value={percentage} aria-label={status + " " + transfer.attachment.name} />
      </div>
      <LibraryError error={error} id={errorId} grid={!!gridErrorId} />
      {!pause && <button className="icon-button danger library-discard" type="button" disabled={busy || choosing} title={discard}
        aria-label={discard + " " + transfer.attachment.name} onClick={() => void action("discard")}><Trash2 size={16} /></button>}
      {!pause && !expired && chooseNew && <button className="icon-button library-choose" type="button" disabled={busy || choosing}
        title={t("Choose save location", "选择保存位置")} aria-label={t("Choose save location", "选择保存位置") + " " + transfer.attachment.name}
        onClick={chooseNew}><Download size={16} /></button>}
      {!expired && <button className="icon-button library-transfer-action" type="button" disabled={busy || choosing}
        aria-label={`${actionLabel} ${transfer.attachment.name}`} aria-describedby={error ? errorId : undefined} title={actionLabel}
        onClick={() => void action(pause ? "pause" : "resume")}>
        {pause ? <Pause size={16} /> : failed ? <RotateCcw size={16} /> : <Play size={16} />}
      </button>}
    </div>;
  }

  return <div className="transfer-progress">
    <div className="transfer-status"><span role="status" className={complete ? "verified" : failed || expired ? "danger" : ""}>
      {complete && <Check size={14} />}{queued && <Clock size={14} aria-hidden />}{status}
    </span>{!complete && <span>{decimalSize(transfer.received)} {t("of", "/")} {decimalSize(total)} · {percentage}%</span>}</div>
    {!complete && <>
      <progress max={100} value={percentage} aria-label={status + " " + transfer.attachment.name} />
      {(failure || transfer.error) && <p className="inline-error" role="alert">{failure || error}</p>}
      <div className="transfer-buttons">
        {running || queued
          ? <button className="icon-button" aria-label={t("Pause", "暂停")} title={t("Pause", "暂停")} onClick={() => void action("pause")} disabled={busy}><Pause size={17} /></button>
          : <>
            {!expired && <button className="icon-button" aria-label={recovery} title={recovery} onClick={() => void action("resume")} disabled={busy}>
              {failed ? <RotateCcw size={17} /> : <Play size={17} />}
            </button>}
            {chooseNew && !expired && <button className="icon-button" title={t("Save as", "另存为")} aria-label={t("Save as", "另存为")} disabled={busy || choosing} onClick={chooseNew}>
              <Download size={17} />
            </button>}
            <button className="icon-button danger" aria-label={discard + " " + transfer.attachment.name}
              title={discard} onClick={() => void action("discard")} disabled={busy}><Trash2 size={15} /></button>
          </>}
      </div>
    </>}
  </div>;
}

export function TransferList({ transfers, onChanged, inChat = false }: {
  transfers: Transfer[]; onChanged: () => void; inChat?: boolean;
}) {
  const { remarks } = useContext(People);
  return <div className="transfer-list">{transfers.map(transfer =>
    <div className="shared-file" key={transfer.direction + transfer.attachment.id}>
      <div className="file-main"><FileIcon file={transfer.attachment} />
        <div className="file-info"><FileName name={transfer.attachment.name} />
          <small>{transfer.direction === "upload" && transfer.status !== "complete" ? t("Not sent yet", "尚未发送")
            : transfer.direction === "upload" ? t("Upload", "上传") : t("Download", "下载")} · {decimalSize(transfer.attachment.size)}</small>
          {!inChat && transfer.sharer && <div className="file-origin"><span className="file-sharer">
            <PersonAvatar user={transfer.sharer} /><span>{displayName(transfer.sharer, remarks)}</span>
          </span></div>}
        </div>
      </div>
      <TransferProgress transfer={transfer} onChanged={onChanged} />
    </div>)}</div>;
}

export function FilesView({ conversation, transfers, revision, recalled, hidden, onChanged }: {
  conversation?: string; transfers: Transfer[]; revision: number; recalled: ReadonlySet<number>;
  hidden: ReadonlySet<number>; onChanged: () => void;
}) {
  const [kind, setKind] = useState<Attachment["kind"] | "">("");
  const [oldestFirst, setOldestFirst] = useState(false);
  const [name, setName] = useState("");
  const searchInput = useRef<HTMLInputElement>(null);
  const [attempt, setAttempt] = useState(0);
  const desktopLibrary = desktop && !conversation;
  const search = { ref: searchInput, value: name, onChange: (event: ChangeEvent<HTMLInputElement>) => setName(event.target.value) };
  function clearFilters() {
    setKind("");
    setName("");
    searchInput.current?.focus();
  }
  return <div className={"files-view" + (conversation ? " chat-files" : "")}>
    {!conversation && <header className={desktopLibrary ? "sr-only" : "workspace-heading"}><h1>{t("Shared files", "共享文件")}</h1></header>}
    <div className={desktopLibrary ? "chat-list-head file-filters" : "file-filters"}>
      {desktopLibrary ? <WorkspaceSearchField {...search} label={t("Search files", "搜索文件")} />
        : <FloatingField {...search} label={t("Search file names", "搜索文件名")}
        fieldClass="search file-search" prefixIcon={<Search size={16} />} type="search" />}
      <Selector aria-label={t("File type", "文件类型")} value={kind} onChange={event => setKind(event.target.value as typeof kind)}>
        <option value="">{t("All types", "所有类型")}</option><option value="file">{t("Files", "文件")}</option><option value="folder">{t("Folders", "文件夹")}</option>
      </Selector>
      <button className="file-sort" type="button" onClick={() => setOldestFirst(value => !value)}
        title={oldestFirst ? t("Show newest first", "按从新到旧排序") : t("Show oldest first", "按从旧到新排序")}>
        {oldestFirst ? t("Oldest first", "最早优先") : t("Newest first", "最新优先")}
        {oldestFirst ? <ArrowUp size={16} aria-hidden /> : <ArrowDown size={16} aria-hidden />}
      </button>
    </div>
    <SharedHistory key={JSON.stringify([conversation, kind, oldestFirst, name, attempt])} retry={() => setAttempt(value => value + 1)} {...{
      conversation, kind, oldestFirst, name, revision, recalled, hidden, transfers, onChanged, clearFilters,
    }} />
  </div>;
}

function SharedHistory({ conversation, kind, oldestFirst, name, revision, recalled, hidden, transfers, onChanged, clearFilters, retry }: {
  conversation?: string; kind: Attachment["kind"] | ""; oldestFirst: boolean; name: string;
  revision: number; recalled: ReadonlySet<number>; hidden: ReadonlySet<number>; transfers: Transfer[];
  onChanged: () => void; clearFilters: () => void; retry: () => void;
}) {
  const read = useCallback((before?: number) => {
    const filter: FileFilter = { conversation_id: conversation, kind: kind || undefined,
      name: name.trim() || undefined, oldest_first: oldestFirst, include_transfer_rows: true };
    return readAttachmentPage(cursor => api.files(filter, cursor), false, recalled, hidden, before);
  }, [conversation, kind, oldestFirst, name, recalled, hidden]);
  // Published uploads keep their original sort position, but their provisional sequence is replaced.
  const { page, failure, loading, older, loadedRevision } = usePage(read, revision, recalled, false, undefined, hidden, true);
  const downloads = new Map(transfers.filter(job => job.direction === "download").map(job => [job.attachment.id, job]));
  const uploads = new Map(transfers.filter(job => job.direction === "upload" && job.status !== "complete").map(job => [job.attachment.id, job]));
  const retryOlder = page?.has_more && page.items.length > 0 && loadedRevision === revision;
  const feedback = failure && <div className="settings-feedback">
    <p className="inline-error" role="alert">{failure}</p>
    <button className="button subtle small" type="button" disabled={loading} onClick={retryOlder ? older : retry}>
      <RotateCcw size={15} aria-hidden />{actions.retry}
    </button>
  </div>;
  if (feedback && !retryOlder) return feedback;
  if (!page) return <p className="muted loading" role="status">{t("Loading files…", "正在加载文件…")}</p>;
  const filtered = !!(kind || name.trim());
  if (page.items.length === 0) return <Blank icon={filtered ? <Search size={27} /> : <FolderOpen size={27} />} title={filtered ? t("No files found", "未找到文件") : t("No shared files yet", "暂无共享文件")}>
    {filtered && <button className="button subtle small" type="button" onClick={clearFilters}>{t("Clear filters", "清除筛选")}</button>}
  </Blank>;
  // A publication may replace a local pending row while an older page is being appended.
  const items = [...new Map(page.items.map(item => [item.attachment!.id, item])).values()];
  const grid = desktop && !conversation;
  return <div className={grid ? "shared-list file-grid" : "shared-list"}>
    {items.map(message => {
      const id = message.attachment!.id;
      const download = downloads.get(id);
      const transfer = message.seq < 0 ? uploads.get(id) ?? download : download;
      return <LibraryFile key={id} {...{ message, transfer, onChanged, grid }} />;
    })}
    {feedback || (page.has_more && <button className="button subtle more" disabled={loading} onClick={() => void older()}>
      {loading ? t("Loading…", "正在加载…") : t("More files", "更多文件")}
    </button>)}
  </div>;
}

function LibraryFile({ message, transfer, onChanged, grid }: {
  message: Message; transfer?: Transfer; onChanged: () => void; grid: boolean;
}) {
  const { remarks } = useContext(People);
  const file = message.attachment!;
  const sender = displayName(message.sender, remarks);
  const { save, saving, reveal, revealing, failure, clearFailure } = useAttachmentActions(onChanged);
  const now = Date.now() + useContext(ServerClockOffset);
  const expired = fileExpired(message, now) || (!message.local_file && transfer?.status === "expired");
  const action = useFileAction(message, transfer, expired, onChanged);
  const errorId = useId();
  const menu = useRowMenu<HTMLElement>();
  useEffect(clearFailure, [file.id, action.local, clearFailure]);
  const error = failure || action.error;
  const busy = saving || action.opening || revealing;
  const canReveal = desktop && action.local && !action.expired && message.seq > 0;
  const revealLabel = t("Open folder", "打开文件夹");
  function revealCopy() {
    if (busy || !canReveal) return;
    action.clearError();
    void reveal(file.id);
  }
  function saveCopy() {
    action.clearError();
    void save(file.id);
  }
  const downloaded = t("Downloaded", "已下载");
  const rowMenu = desktop && message.seq > 0 && !action.pending && !action.expired
    ? menu([saveFileItem(saveCopy, busy)]) : {};
  return <article className="library-file" data-attachment={file.id}
    data-menu-state={[message.seq, canReveal, busy, action.pending, action.expired].join(":")} {...rowMenu}>
    <button type="button" className="file-main" aria-disabled={!action.enabled || busy}
      onClick={action.enabled && !busy ? () => { clearFailure(); void action.activate(); } : undefined} aria-busy={action.opening}
      aria-describedby={error ? errorId : undefined} title={action.enabled ? (action.saveOnly ? undefined : action.label) : file.name}>
      <FileIcon file={file} />
      <span className="file-info">
        {action.enabled && <span className="sr-only">{action.label} </span>}
        <FileName name={file.name} />
        <span className="library-meta">
          <PersonAvatar user={message.sender} />
          <span className="library-sender" title={sender}>{sender}</span>
          <span>{decimalSize(file.size)}</span>
          {message.created_at > 0 && <ChatTime value={message.created_at} />}
          {!grid && (action.saveOnly && !action.pending && !action.expired ? <span>{action.label}</span>
            : action.local && <Check size={14} aria-label={downloaded} />)}
        </span>
        {grid && !action.pending && !expired && !error && message.seq > 0 &&
          <span className="file-grid-state" aria-hidden={action.saveOnly || undefined}>{action.saveOnly ? action.label : action.local
            ? <><Check size={14} aria-hidden />{downloaded}</> : t("Not downloaded", "未下载")}</span>}
      </span>
    </button>
    <div className="library-actions">
      {transfer && action.pending ? <TransferProgress transfer={transfer} onChanged={onChanged} compact
        chooseNew={message.seq > 0 && transfer.direction === "download" && !mobile ? saveCopy : undefined}
        choosing={saving} pickerError={error} gridErrorId={grid ? errorId : undefined} />
        : action.expired ? <span role="status" className="library-expired" title={t("Ask the sender to resend it.", "请联系发送者重发。")}>{t("Expired", "已过期")}</span>
        : message.seq > 0 && <>
          <LibraryError error={error} id={errorId} grid={grid} />
          {mobile ? action.local && <AttachmentDownload file={file} transfer={transfer} onChanged={onChanged} ready /> : canReveal ?
            <button className="icon-button file-export file-reveal" type="button" disabled={busy} onClick={revealCopy}
              title={revealLabel} aria-label={`${revealLabel} ${file.name}`} aria-describedby={error ? errorId : undefined}>
              {revealing ? <LoaderCircle size={18} className="preview-spinner" /> : <FolderOpen size={19} />}
            </button> : null}
        </>}
    </div>
  </article>;
}
