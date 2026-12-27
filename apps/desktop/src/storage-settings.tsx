import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import { errorMessage } from "./api";
import type { CacheCleanupReport, Conversation, ConversationStorage, Directory, StorageStats as Usage } from "./api";
import { Avatar, Dialog, GroupAvatar, SegmentedControl, chatName } from "./common";
import { decimalSize } from "./file-labels";
import { ChevronRight, HardDrive, LoaderCircle, MessageSquare, RefreshCw } from "./icons";
import { actions, t } from "./locale";

export type { CacheCleanupReport, ConversationStorage };

type StorageVolume = {
  name: string;
  zibblu_bytes: number;
  total_bytes: number | null;
  free_bytes: number | null;
};

export type StorageStats = Usage & { volumes?: StorageVolume[] };

function size(bytes: number) {
  return bytes >= 1e12 ? (bytes / 1e12).toFixed(1) + " TB" : decimalSize(bytes);
}

function StorageOverview({ stats, confirm }: { stats: StorageStats; confirm: () => void }) {
  const [highlight, setHighlight] = useState<string>();
  const parts = [
    { key: "media", label: t("Media & files", "媒体与文件"), bytes: stats.conversation_media_bytes },
    { key: "app", label: t("Application", "应用程序"), bytes: stats.app_bytes },
    { key: "chat", label: t("Chat history", "聊天记录"), bytes: stats.database_bytes },
    { key: "pending", label: t("Pending sends", "待发送"), bytes: stats.outbox_bytes },
    { key: "cache", label: t("Cache", "缓存"), bytes: stats.public_cache_and_temp_bytes },
  ];
  const total = stats.total_bytes;
  const [amount, unit] = size(total).split(" ");
  // A scan can straddle a file change. Never resize one category to balance a stale total.
  const valid = total > 0 && parts.every(part => part.bytes >= 0)
    && parts.reduce((sum, part) => sum + part.bytes, 0) === total;
  let offset = 0;
  const arcs = valid ? parts.filter(part => part.bytes > 0).map(part => {
    const start = offset;
    offset += part.bytes;
    return { ...part, start: start / total * 100, length: part.bytes / total * 100 };
  }) : [];
  const cleanup = t("Clear cache", "清理缓存");
  return <div className="storage-overview">
    <div className="storage-ring">
      <svg viewBox="0 0 120 120" aria-hidden="true" fill="none" strokeWidth="10">
        <circle cx="60" cy="60" r="52" stroke="var(--soft)" />
        <g transform="rotate(-90 60 60)">
          {arcs.map(part => <circle key={part.key} className={"slice-" + part.key} cx="60" cy="60" r="52"
            strokeWidth={highlight === part.key ? 12 : 10}
            pathLength="100" strokeDasharray={part.length + " 100"} strokeDashoffset={-part.start} />)}
          {arcs.map((part, index) => arcs.length > 1 && part.length > 1
            && arcs[(index + arcs.length - 1) % arcs.length].length > 1 &&
            <path key={part.key} d="M105 60h14" strokeWidth="1.6" stroke="var(--panel)"
              transform={"rotate(" + part.start * 3.6 + " 60 60)"} />)}
        </g>
      </svg>
      <div className="storage-summary-total">
        <span>{t("On device", "本机占用")}</span>
        <strong>{amount} <small>{unit}</small></strong>
      </div>
    </div>
    <dl className="storage-breakdown" onPointerLeave={() => setHighlight(undefined)}>
      {parts.map(part => <div key={part.key} className={"storage-breakdown-row slice-" + part.key}
        onPointerEnter={event => { if (event.pointerType === "mouse") setHighlight(part.key); }}>
        <dt>{part.label}
          {part.key === "cache" && part.bytes > 0 && <button type="button" className="storage-clear-button"
            title={cleanup} aria-label={cleanup} aria-haspopup="dialog" onClick={confirm}>
            <svg viewBox="0 0 20 20" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="1.5"
              strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
              <path d="m15 2-5 6M6 9l2.2-2.4 5 4.2L11 13.5M6 9c-.2 1.8-1.5 3.6-4 4.3C4.4 16 8 17 13 17l-2-3.5L6 9Zm2 5.5L7 16" />
              <path d="M16.5 6v3m-1.5-1.5h3" />
            </svg>
            {t("Clear", "清理")}
          </button>}
        </dt>
        <dd>{size(part.bytes)}</dd>
      </div>)}
    </dl>
  </div>;
}

function DiskUsage({ volume }: { volume: StorageVolume }) {
  const { total_bytes: total, free_bytes: free, zibblu_bytes: zibblu } = volume;
  const used = total !== null && total > 0 && free !== null && free >= 0 && free <= total ? total - free : null;
  const parts = used !== null && free !== null && zibblu >= 0 && zibblu <= used
    ? [
        { label: "Zibblu", bytes: zibblu },
        { label: t("Other", "其他"), bytes: used - zibblu },
        { label: t("Free", "可用"), bytes: free },
      ]
    : [];
  return <div className="storage-volume">
    <div className="storage-volume-heading">
      <strong><HardDrive size={17} aria-hidden="true" />{volume.name || t("Unknown drive", "未知磁盘")}</strong>
      {used !== null && total !== null
        ? <span>{t("Used", "已用")} {size(used)} / {size(total)}</span>
        : <span>{t("Capacity unavailable", "无法读取磁盘容量")}</span>}
    </div>
    {total !== null && parts.length > 0 && <>
      <div className="storage-volume-bar" aria-hidden="true">
        {parts.map(part => <span key={part.label} style={{ width: part.bytes / total * 100 + "%" }} />)}
      </div>
      <ul className="storage-volume-legend">{parts.map(part =>
        <li key={part.label}>{part.label} {size(part.bytes)}</li>,
      )}</ul>
    </>}
    {parts.length === 0 && <span className="muted">Zibblu {size(zibblu)}{used !== null
      ? t(" · Breakdown unavailable", " · 暂无占用明细") : ""}</span>}
  </div>;
}

type ConversationProps = {
  ownId: string;
  conversations: Conversation[];
  remarks: Directory["remarks"];
  avatars: Directory["avatars"];
};

type Measure = "total_bytes" | "media_bytes" | "files_bytes";

function ConversationUsage({ rows, conversations, ownId, remarks, avatars }: ConversationProps & {
  rows: ConversationStorage[];
}) {
  const [measure, setMeasure] = useState<Measure>("total_bytes");
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});
  const id = useId();
  const byId = useMemo(() => new Map(conversations.map(chat => [chat.id, chat])), [conversations]);
  const ordered = useMemo(() => rows.filter(item => measure === "total_bytes" || item[measure] > 0)
    .sort((a, b) => b[measure] - a[measure] || a.conversation_id.localeCompare(b.conversation_id)), [measure, rows]);
  const title = t("Storage by chat", "会话占用");
  return <section className="storage-conversations" aria-label={title}>
    <div className="storage-conv-heading">
      <h2>{title}</h2>
      {rows.length > 0 && <SegmentedControl<Measure> className="storage-filter" label={t("Show usage for", "统计类型")}
        value={measure} onChange={setMeasure} options={[
          { value: "total_bytes", label: t("All", "全部") },
          { value: "media_bytes", label: t("Media", "图片与视频") },
          { value: "files_bytes", label: t("Files", "文件") },
        ]} />}
    </div>
    {!ordered.length ? <p className="storage-empty" role="status">
      <MessageSquare size={20} aria-hidden="true" />
      {measure === "media_bytes" ? t("No photos or videos", "暂无图片与视频")
        : measure === "files_bytes" ? t("No files", "暂无文件") : t("No chat storage yet", "暂无会话占用")}
    </p> : <div className="storage-conv-list">
      {ordered.map(item => {
        const chat = byId.get(item.conversation_id);
        const name = chat ? chatName(chat, ownId, remarks) : t("Other local chat", "其他本地会话");
        const peer = chat?.members.find(member => member.id !== ownId);
        const version = peer && avatars[peer.id];
        const open = !!expanded[item.conversation_id];
        const detailId = id + "-" + item.conversation_id;
        return <div className="storage-conv-item" key={item.conversation_id}>
          <button className="storage-conv-toggle" type="button" aria-expanded={open}
            aria-controls={open ? detailId : undefined}
            onClick={() => setExpanded(current => ({ ...current, [item.conversation_id]: !open }))}>
            {chat && chat.title !== null ? <GroupAvatar chat={chat} /> : peer ? <Avatar
              seed={peer.id} gender={peer.gender} name={name} cached={version ? { id: peer.id, version } : undefined} />
              : <span className="storage-unknown"><MessageSquare size={18} aria-hidden="true" /></span>}
            <span dir="auto" className="storage-conv-name" title={name}>{name}</span>
            <span className="storage-conv-total">{size(item[measure])}</span>
            <ChevronRight className="storage-conv-chevron" size={15} aria-hidden="true" />
          </button>
          {open && <dl className="storage-conv-details" id={detailId}>
            <div><dt>{t("Photos & videos", "图片与视频")}</dt><dd>{size(item.media_bytes)}</dd></div>
            <div><dt>{item.chat_data_estimated ? t("Chat history (estimated)", "聊天记录（估算）")
              : t("Chat history", "聊天记录")}</dt><dd>{size(item.chat_data_bytes)}</dd></div>
            <div><dt>{t("Files & archives", "文件与压缩包")}</dt><dd>{size(item.files_bytes)}</dd></div>
          </dl>}
        </div>;
      })}
    </div>}
  </section>;
}

function cleanupResult(report: CacheCleanupReport) {
  const { removed_public_files: cached, removed_temp_files: temp, reclaimed_bytes: reclaimed } = report;
  if (!reclaimed && !cached && !temp) return t("No cache to clear", "暂无可清理的缓存");
  return t(
    `Freed ${size(reclaimed)} · Cached items ${cached} · Temporary files ${temp}`,
    `已释放 ${size(reclaimed)} · 缓存 ${cached} 项 · 临时文件 ${temp} 项`,
  );
}

function CleanupIllustration() {
  return <svg className="storage-sweep" viewBox="0 0 148 104" fill="none" aria-hidden="true">
    <ellipse cx="75" cy="90" rx="55" ry="4" fill="var(--blue-bg)" />
    <g className="storage-broom">
      <path d="M76 52 113 12" stroke="var(--accent)" strokeWidth="10" strokeLinecap="round" />
      <path d="m81 44 31-33" stroke="#679ff3" strokeWidth="5" strokeLinecap="round" />
      <path d="M62 46c-4 14-12 24-31 29 7 10 25 15 47 12 1-7 5-17 12-22Z" fill="#95cdff" />
      <path d="M78 57c-3 11-11 21-23 29 6 1 15 2 23 1 1-7 5-17 12-22Z" fill="#5daaf8" />
      <path d="m60 48 5-7q4-5 9-1l20 17q4 4 0 8l-6 6Z" fill="var(--primary)" />
      <path d="m81 46 13 11q4 4 0 8l-6 6-13-11Z" fill="var(--accent)" />
      <path d="M52 84q6-4 9-9m2 12 6-6" stroke="white" strokeWidth="2.5" strokeLinecap="round" />
    </g>
    <path d="M43 24q1 10 11 11-10 1-11 11-1-10-11-11 10-1 11-11" fill="var(--usage-cache)" />
    <path d="M112 52q1 7 8 8-7 1-8 8-1-7-8-8 7-1 8-8" fill="var(--usage-chat)" />
    <circle cx="24" cy="57" r="3" fill="var(--usage-app)" />
  </svg>;
}

export function StorageSettings({ revision, loadStats, clearCache, clearAiPromptItems, ...props }: ConversationProps & {
  revision: number;
  loadStats: () => Promise<StorageStats>;
  clearCache: () => Promise<CacheCleanupReport>;
  clearAiPromptItems: (owner: string) => Promise<void>;
}) {
  const [stats, setStats] = useState<StorageStats>();
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState("");
  const [confirming, setConfirming] = useState<"cache" | "ai">();
  const cleaningAi = confirming === "ai";
  const [clearing, setClearing] = useState(false);
  const [clearError, setClearError] = useState("");
  const [cleanupReport, setCleanupReport] = useState<CacheCleanupReport | "ai">();
  const cleanupStatus = useRef<HTMLParagraphElement>(null);
  useEffect(() => {
    // The clear button leaves the tab order when the last byte is gone.
    if (cleanupReport && (cleanupReport === "ai" ? stats?.ai_prompt_bytes : stats?.public_cache_and_temp_bytes) === 0
      && document.activeElement === document.body) {
      cleanupStatus.current?.focus({ preventScroll: true });
    }
  }, [cleanupReport, stats?.public_cache_and_temp_bytes, stats?.ai_prompt_bytes]);
  const loadSeq = useRef(0);
  const loadStatsRef = useRef(loadStats);
  loadStatsRef.current = loadStats;
  const mounted = useRef(true);

  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);

  const refreshStats = useCallback(async () => {
    const seq = ++loadSeq.current;
    setLoadError("");
    setLoading(true);
    try {
      const next = await loadStatsRef.current();
      if (mounted.current && seq === loadSeq.current) setStats(next);
    } catch (error) {
      if (mounted.current && seq === loadSeq.current) setLoadError(errorMessage(error));
    } finally {
      if (mounted.current && seq === loadSeq.current) setLoading(false);
    }
  }, []);

  useEffect(() => { void refreshStats(); }, [revision, refreshStats]);

  async function runCleanup() {
    if (clearing || !confirming) return;
    setClearing(true);
    setClearError("");
    setCleanupReport(undefined);
    try {
      const report = cleaningAi ? await clearAiPromptItems(props.ownId).then(() => "ai" as const) : await clearCache();
      if (!mounted.current) return;
      setConfirming(undefined);
      setCleanupReport(report);
      void refreshStats();
    } catch (error) {
      if (mounted.current) {
        setClearError(errorMessage(error));
        if (cleaningAi) void refreshStats();
      }
    } finally {
      if (mounted.current) setClearing(false);
    }
  }

  return <div className="storage-settings">
    <section className="storage-main" aria-label={t("Storage breakdown", "占用明细")}>
      {loading && !stats && <p className="storage-loading" role="status">
        <LoaderCircle size={18} aria-hidden="true" />{t("Checking storage…", "正在统计…")}
      </p>}
      {loadError && <div className="storage-error">
        <p role="alert">{stats && t("Showing previous results. ", "当前显示上次统计结果。")}{loadError}</p>
        <button className="button subtle small" type="button" onClick={() => void refreshStats()}>
          <RefreshCw size={14} aria-hidden="true" />{t("Retry scan", "重新统计")}
        </button>
      </div>}
      {stats && <StorageOverview stats={stats} confirm={() => { setClearError(""); setConfirming("cache"); }} />}
      {stats && <div className="storage-ai-items">
        <div>
          <strong>{t("AI prompt attachments", "AI 提问附件")}</strong>
          <small>{t("Local copies, previews and chat cards", "本机副本、缩略图和会话名片")}</small>
        </div>
        <span>{size(stats.ai_prompt_bytes)}</span>
        <button type="button" className="storage-clear-button" aria-haspopup="dialog"
          aria-label={t("Clear AI prompt attachments", "清理 AI 提问附件")} disabled={!stats.ai_prompt_bytes}
          onClick={() => { setClearError(""); setConfirming("ai"); }}>{t("Clear", "清理")}</button>
      </div>}
      <p className="storage-status-line" role="status" ref={cleanupStatus} tabIndex={-1}>
        {cleanupReport === "ai" ? t("Cleared local attachments and chat cards.", "已清理本机的提问附件和会话名片。")
          : cleanupReport && cleanupResult(cleanupReport)}
      </p>
    </section>
    {!!stats?.volumes?.length && <section className="storage-disks" aria-label={t("Drives", "磁盘")}>
      {stats.volumes.map((volume, index) => <DiskUsage key={volume.name + index} volume={volume} />)}
    </section>}
    {stats && <ConversationUsage {...props} rows={stats.conversations} />}
    {confirming && <Dialog className="storage-confirm" title={cleaningAi
      ? t("Clear AI prompt attachments?", "清理 AI 提问附件？") : t("Clear cache?", "清理缓存？")}
      closeDisabled={clearing} close={() => setConfirming(undefined)}>
      <div className="storage-confirm-body">
        <CleanupIllustration />
        <dl className="storage-scope">
          <dt>{t("Clear", "清理")}</dt>
          <dd>{cleaningAi ? t("All saved AI prompt copies, previews and chat cards for this account on this device",
            "本机当前账号的全部提问附件副本、缩略图和会话名片") : t("Unused cache and temporary files", "不再使用的缓存和临时文件")}</dd>
          <dt>{t("Keep", "保留")}</dt>
          <dd>{cleaningAi ? t("Questions, answers, original files and chats", "提问文字、回答、原文件和聊天记录")
            : t("Chats, media, files and pending sends", "聊天记录、媒体、文件和待发内容")}</dd>
        </dl>
        {clearError && <p className="inline-error" role="alert">{clearError}</p>}
        <div className="dialog-actions">
          <button className="button subtle" type="button" disabled={clearing}
            onClick={() => setConfirming(undefined)}>{actions.cancel}</button>
          <button className="button primary" type="button" disabled={clearing} aria-busy={clearing}
            onClick={() => void runCleanup()}>
            {clearing && <LoaderCircle size={15} aria-hidden="true" />}
            {clearing ? t("Clearing…", "清理中…") : clearError ? t("Retry cleanup", "重试清理") : t("Clear", "清理")}
          </button>
        </div>
      </div>
    </Dialog>}
  </div>;
}
