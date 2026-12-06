import { Archive, ArrowDown, ArrowUp, Check, Download, File, FolderOpen, MoreHorizontal, Pause, Play, RotateCcw, Search, Trash2, UserRound } from "lucide-react";
import { useCallback, useContext, useState } from "react";
import { api, errorMessage, fileExpired } from "./api";
import type { Attachment, FileFilter, Message, Transfer, User } from "./api";
import { mediaKind, readAttachmentPage } from "./attachment-media";
import { Blank, People, PersonAvatar, SegmentedControl, bytes, dateTimeLabel, displayName, usePage } from "./common";
import { useMenu } from "./context-menu";
import type { MenuItem } from "./context-menu";

export function FileIcon({ file }: { file: Attachment }) {
  const Icon = file.kind === "folder" ? FolderOpen : file.name.toLowerCase().endsWith(".zip") ? Archive : File;
  return <span className={"file-icon" + (file.kind === "folder" ? " folder-icon" : "")}><Icon size={19} /></span>;
}

export function SharedFile({ message, transfer, onChanged, inChat = false, previewStatus, expired = fileExpired(message) }: {
  message: Message; transfer?: Transfer; onChanged: () => void; inChat?: boolean; previewStatus?: string; expired?: boolean;
}) {
  const file = message.attachment!;
  const { remarks, open } = useContext(People);
  const openMenu = useMenu();
  const { save, saving } = useAttachmentSave(onChanged);
  const extension = file.name.includes(".") ? file.name.split(".").at(-1)!.toUpperCase() : "";
  const type = file.kind === "folder" ? "Folder ZIP" : mediaKind(file) === "image" ? "Image"
    : mediaKind(file) === "video" ? "Video" : extension.length > 8 || !extension ? "File" : extension;
  const isExpired = expired || transfer?.status === "expired";

  function rowActions(): MenuItem[] {
    const items: MenuItem[] = [];
    if (!isExpired && (!transfer || transfer.status === "complete")) {
      items.push({ label: transfer ? "Save again…" : "Save to device…", icon: <Download size={15} />, disabled: saving, action: () => void save(file.id) });
    }
    if (transfer && transfer.status !== "complete") {
      if (transfer.status === "running" || transfer.status === "queued") {
        items.push({ label: "Pause transfer", icon: <Pause size={15} />, action: () => void api.transferAction("pause", transfer).then(onChanged).catch(() => {}) });
      } else if (!isExpired) {
        items.push({ label: transfer.status === "failed" ? "Retry transfer" : "Resume transfer", icon: <Play size={15} />, action: () => void api.transferAction("resume", transfer).then(onChanged).catch(() => {}) });
      }
      items.push({ label: "Discard transfer", icon: <Trash2 size={15} />, action: () => void api.transferAction("discard", transfer).then(onChanged).catch(() => {}) });
    }
    if (!inChat) {
      items.push({ label: "View sender profile", icon: <UserRound size={15} />, action: () => open?.(message.sender) });
    }
    return items;
  }

  return <article className={"shared-file" + (inChat ? " chat-file-card" : " file-row")} aria-label={file.name}
    onContextMenu={!inChat ? event => {
      const items = rowActions();
      if (!items.length) return;
      event.preventDefault();
      openMenu(event.currentTarget, items, event.clientX || event.clientY ? { x: event.clientX, y: event.clientY } : undefined);
    } : undefined}>
    <div className="file-main">
      <FileIcon file={file} />
      <div className="file-info">
        <strong title={file.name}>{file.name}</strong>
        <small>
          {type} · {bytes(file.size)}
          {!inChat && <> · <button type="button" className="inline-person-link" onClick={() => open?.(message.sender)}>
            {displayName(message.sender, remarks)}
          </button> · {dateTimeLabel(message.created_at)}</>}
        </small>
      </div>
    </div>
    {isExpired
      ? <small className="file-preview-status" role="status">File expired. Ask the sender to share it again.</small>
      : <div className="file-row-controls">
        {previewStatus && <small className="file-preview-status" role="status">{previewStatus}</small>}
        <AttachmentDownload file={file} transfer={transfer} onChanged={onChanged} />
        {!inChat && <button type="button" className="icon-button compact-btn file-row-more" aria-label={"More actions for " + file.name}
          aria-haspopup="menu" onClick={event => openMenu(event.currentTarget, rowActions())}>
          <MoreHorizontal size={16} />
        </button>}
      </div>}
  </article>;
}

export function useAttachmentSave(onChanged: () => void) {
  const [saving, setSaving] = useState(false);
  const [failure, setFailure] = useState("");

  async function save(id: string) {
    if (saving) return;
    setSaving(true);
    setFailure("");
    try { if (await api.save(id)) onChanged(); }
    catch (error) { setFailure(errorMessage(error)); }
    finally { setSaving(false); }
  }

  return { save, saving, failure };
}

export function AttachmentDownload({ file, transfer, onChanged, hideSave = false }: {
  file: Attachment; transfer?: Transfer; onChanged: () => void; hideSave?: boolean;
}) {
  const { save, saving, failure } = useAttachmentSave(onChanged);
  return <div className="attachment-download">
    {(!transfer || transfer.status === "complete") && (!hideSave || transfer) && <div className="file-download-actions">
      {transfer && <span className="verified"><Check size={13} /> Verified</span>}
      {!hideSave && <button className="button subtle small" onClick={() => void save(file.id)} disabled={saving} aria-label={`Save ${file.name}`}>
        <Download size={14} /> {saving ? "Choosing…" : transfer ? "Save again" : "Save"}
      </button>}
    </div>}
    {transfer && transfer.status !== "complete" &&
      <TransferProgress transfer={transfer} onChanged={onChanged} chooseNew={() => void save(file.id)} choosing={saving} />}
    {failure && <p className="inline-error" role="alert">{failure}</p>}
  </div>;
}

function TransferProgress({ transfer, onChanged, chooseNew, choosing }: {
  transfer: Transfer; onChanged: () => void; chooseNew?: () => void; choosing?: boolean;
}) {
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState("");
  const running = transfer.status === "running";
  const queued = transfer.status === "queued";
  const failed = transfer.status === "failed";
  const expired = transfer.status === "expired";
  const complete = transfer.status === "complete";
  const total = transfer.attachment.size;
  const percentage = total > 0 ? Math.floor(transfer.received * 100 / total) : complete ? 100 : 0;
  const status = complete ? (transfer.direction === "upload" ? "Shared & verified" : "Verified")
    : expired ? "Expired" : failed ? "Failed" : running
      ? percentage === 100 ? "Verifying…" : transfer.direction === "upload" ? "Uploading" : "Downloading"
      : queued ? "Queued" : "Paused";

  async function action(name: "pause" | "resume" | "discard") {
    setBusy(true);
    setFailure("");
    try { await api.transferAction(name, transfer); onChanged(); }
    catch (error) { setFailure(errorMessage(error)); }
    finally { setBusy(false); }
  }

  return <div className="transfer-progress">
    <div className="transfer-status"><span className={complete ? "verified" : failed || expired ? "danger" : ""}>
      {complete && <Check size={13} />}{status}
    </span>{!complete && <span>{bytes(transfer.received)} / {bytes(total)} · {percentage}%</span>}</div>
    {!complete && <>
      <progress max={100} value={percentage} aria-label={status + " " + transfer.attachment.name} />
      {(failure || transfer.error) && <p className="inline-error" role="alert">{failure || transfer.error}</p>}
      <div className="transfer-buttons">
        {running || queued
          ? <button className="button subtle small" onClick={() => void action("pause")} disabled={busy}><Pause size={13} /> Pause</button>
          : <>
            {!expired && <button className="button subtle small" onClick={() => void action("resume")} disabled={busy}>
              {failed ? <RotateCcw size={13} /> : <Play size={13} />}{failed ? "Retry" : "Resume"}
            </button>}
            {chooseNew && !expired && <button className="button subtle small" disabled={busy || choosing} onClick={chooseNew}>Save as…</button>}
            <button className="icon-button compact-btn danger" aria-label={"Discard transfer for " + transfer.attachment.name}
              title="Discard partial transfer" onClick={() => void action("discard")} disabled={busy}><Trash2 size={14} /></button>
          </>}
      </div>
    </>}
  </div>;
}

export function TransferList({ transfers, onChanged, inChat = false }: {
  transfers: Transfer[]; onChanged: () => void; inChat?: boolean;
}) {
  const { remarks } = useContext(People);
  return <div className={"transfer-list" + (inChat ? "" : " flat-list surface")}>{transfers.map(transfer =>
    <div className={"shared-file" + (inChat ? "" : " file-row")} key={transfer.direction + transfer.attachment.id}>
      <div className="file-main">
        {!inChat && transfer.sharer && <span className="file-sharer">
          <PersonAvatar user={transfer.sharer} />
        </span>}
        <FileIcon file={transfer.attachment} />
        <div className="file-info"><strong title={transfer.attachment.name}>{transfer.attachment.name}</strong>
          <small>{transfer.direction === "upload" && transfer.status !== "complete" ? "Uploading"
            : transfer.direction === "upload" ? "Upload" : "Download"} · {bytes(transfer.attachment.size)}
            {!inChat && transfer.sharer && ` · ${displayName(transfer.sharer, remarks)}`}</small>
        </div>
      </div>
      <TransferProgress transfer={transfer} onChanged={onChanged} />
    </div>)}</div>;
}

export function FilesView({ conversation, people, transfers, revision, recalled, hidden, onChanged }: {
  conversation?: string; people: User[]; transfers: Transfer[]; revision: number; recalled: ReadonlySet<number>;
  hidden: ReadonlySet<number>; onChanged: () => void;
}) {
  const { remarks } = useContext(People);
  const [tab, setTab] = useState<"shared" | "transfers">("shared");
  const [person, setPerson] = useState("");
  const [kind, setKind] = useState<Attachment["kind"] | "">("");
  const [oldestFirst, setOldestFirst] = useState(false);
  const [name, setName] = useState("");
  const jobs = transfers.filter(transfer => !conversation || transfer.conversation_id === conversation);
  const pending = jobs.filter(transfer => transfer.status !== "complete").length;

  return <div className={"files-view" + (conversation ? " chat-files" : "")}>
    {!conversation && <header className="files-header">
      <h1>Files</h1>
      <SegmentedControl
        label="Files view"
        value={tab}
        onChange={setTab}
        options={[
          { value: "shared", label: "Shared files" },
          { value: "transfers", label: "Transfers", badge: pending > 0 ? <span className="inline-badge">{pending}</span> : undefined },
        ]}
      />
    </header>}
    {tab === "shared" ? <>
      <div className="filters-bar">
        <label className="search file-search"><Search size={15} />
          <input type="search" aria-label="Filter by file name" value={name} onChange={event => setName(event.target.value)} placeholder="Filter file names" />
        </label>
        {!conversation && <select aria-label="Filter by sender" value={person} onChange={event => setPerson(event.target.value)}>
          <option value="">Everyone</option>
          {people.map(user => <option key={user.id} value={user.id}>{displayName(user, remarks)}</option>)}
        </select>}
        <select aria-label="Filter by attachment type" value={kind} onChange={event => setKind(event.target.value as typeof kind)}>
          <option value="">All types</option><option value="file">Files</option><option value="folder">Folders</option>
        </select>
        <button className="button subtle file-sort" type="button" onClick={() => setOldestFirst(value => !value)}
          aria-label={`Sort by time, ${oldestFirst ? "oldest" : "newest"} first`}
          title={oldestFirst ? "Show newest first" : "Show oldest first"}>
          {oldestFirst ? <ArrowUp size={15} /> : <ArrowDown size={15} />}{oldestFirst ? "Oldest" : "Newest"}
        </button>
      </div>
      <SharedHistory key={JSON.stringify([conversation, person, kind, oldestFirst, name])} {...{
        conversation, person, kind, oldestFirst, name, revision, recalled, hidden, jobs, onChanged,
      }} />
    </> : jobs.length
      ? <TransferList transfers={jobs} onChanged={onChanged} />
      : <Blank icon={<Download size={26} />} title="No active transfers" />}
  </div>;
}

function SharedHistory({ conversation, person, kind, oldestFirst, name, revision, recalled, hidden, jobs, onChanged }: {
  conversation?: string; person: string; kind: Attachment["kind"] | ""; oldestFirst: boolean; name: string;
  revision: number; recalled: ReadonlySet<number>; hidden: ReadonlySet<number>; jobs: Transfer[]; onChanged: () => void;
}) {
  const read = useCallback((before?: number) => {
    const filter: FileFilter = { conversation_id: conversation, sender_id: person || undefined, kind: kind || undefined,
      name: name.trim() || undefined, oldest_first: oldestFirst };
    return readAttachmentPage(cursor => api.files(filter, cursor), false, recalled, hidden, before);
  }, [conversation, person, kind, oldestFirst, name, recalled, hidden]);
  const { page, failure, loading, older } = usePage(read, revision, recalled, false, undefined, hidden, oldestFirst);
  const downloads = new Map(jobs.filter(job => job.direction === "download").map(job => [job.attachment.id, job]));
  if (failure) return <p className="inline-error" role="alert">{failure}</p>;
  if (!page) return <p className="muted loading" role="status">Loading shared files…</p>;
  if (page.items.length === 0) return <Blank icon={<FolderOpen size={26} />} title={person || kind || name ? "No matching files" : "No shared files yet"} />;
  return <div className="shared-list flat-list surface">
    {page.items.map(message => <SharedFile key={message.conversation_id + ":" + message.seq} message={message}
      transfer={downloads.get(message.attachment!.id)} onChanged={onChanged} />)}
    {page.has_more && <div className="flat-list-more"><button className="button subtle small" disabled={loading} onClick={() => void older()}>Load more</button></div>}
  </div>;
}
