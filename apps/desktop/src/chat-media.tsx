import { PreviewWait } from "./preview-wait";
import { desktop } from "./platform";
import { ChevronLeft, ChevronRight, Image, Play, RotateCcw, Video } from "./icons";
import { useCallback, useContext, useEffect, useMemo, useRef, useState } from "react";
import { api, errorMessage, fileExpired } from "./api";
import type { Attachment, ImageSize, Message, Transfer } from "./api";
import { canPreview, mediaKind, readAttachmentPage } from "./attachment-media";
import { Blank, Dialog, ServerClockOffset, usePage } from "./common";
import { AttachmentDownload, SharedFile, TransferList } from "./files";
import { t } from "./locale";
import { thumbnailKey, useWorkspaceImage, videoCoverKey, WorkspaceImages } from "./workspace-image";

type ChatMediaScope = {
  conversation: string; revision: number; recalled: ReadonlySet<number>; hidden: ReadonlySet<number>;
};
type PreviewState = "loading" | "ready" | "failed";

function thumbnailStyle(size?: ImageSize) {
  if (!size || !size[0] || !size[1]) return;
  const [width, height] = size;
  return { width: Math.min(1, width / height) * 320, aspectRatio: `${width} / ${height}` };
}

function MediaTile({ message, open, fitImage, size: hint }: {
  message: Message; open: () => void; fitImage?: boolean; size?: ImageSize;
}) {
  const file = message.attachment!;
  const kind = mediaKind(file);
  const resources = useContext(WorkspaceImages);
  const [state, setState] = useState<PreviewState>(canPreview(file) ? "loading" : "failed");
  const [visible, setVisible] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const [onlineSize, setOnlineSize] = useState<ImageSize>();
  const [cachedLocally, setCachedLocally] = useState(Boolean(message.local_file));
  const clockOffset = useContext(ServerClockOffset);
  const access = resources?.previewAccess(message.conversation_id, message.seq);
  const allowed = !resources || !!access;
  const cachedMedia = (kind === "image" || kind === "video") && access === "cached" && canPreview(file);
  const key = cachedMedia && allowed
    ? (kind === "video" ? videoCoverKey(message, file) : thumbnailKey(message, file))
    : undefined;
  const expires = !message.local_file && !cachedLocally && message.expires_at != null
    ? message.expires_at - clockOffset : Infinity;
  const readCover = useCallback(() => api.previewVideoCoverBytes(file.id), [file.id]);
  const { url, size, failed } = useWorkspaceImage(
    key,
    file.id,
    undefined,
    expires,
    attempt,
    visible,
    kind === "video" ? readCover : undefined,
  );
  useEffect(() => {
    if (message.local_file || url) setCachedLocally(true);
  }, [message.local_file, url]);
  // Retry briefly if a freshly sent video's cover is still being transcoded on the server.
  useEffect(() => {
    if (kind !== "video" || !cachedMedia || !failed || attempt >= 4 || !visible) return;
    const timer = window.setTimeout(() => setAttempt(value => value + 1), 1500 * (attempt + 1));
    return () => window.clearTimeout(timer);
  }, [kind, cachedMedia, failed, attempt, visible]);
  const status = !allowed ? "failed" : cachedMedia ? (url ? "ready" : failed ? "failed" : "loading") : state;
  // WebView can reuse a decoded image at the same URL even when the response says no-store.
  const onlineQuery = useMemo(() => access === "online" ? `view=${crypto.randomUUID()}` : "", [access]);
  const element = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    const target = element.current;
    if (!target || !canPreview(file)) return;
    const observer = new IntersectionObserver(entries => {
      if (entries.some(entry => entry.isIntersecting)) {
        setVisible(true);
        observer.disconnect();
      }
    });
    observer.observe(target);
    return () => observer.disconnect();
  }, [file.id]);

  return <button ref={element} type="button" className="media-tile" data-ready={status === "ready" ? "" : undefined}
    data-cached-image={cachedMedia ? "" : undefined}
    data-fit-image={fitImage ? "" : undefined} style={fitImage ? thumbnailStyle(hint ?? size ?? onlineSize) : undefined}
    onClick={() => {
      if (status === "failed" && canPreview(file)) {
        setState("loading");
        setAttempt(value => value + 1);
      }
      open();
    }}
    aria-label={(kind === "video" ? t("Open video", "打开视频") : t("Open image", "打开图片")) + " " + file.name}>
    {cachedMedia ? url && <img key="cached" src={url} alt="" /> : visible && status !== "failed" && (kind === "image"
      ? <img key="online" src={api.mediaUrl(file.id, "thumbnail") + (onlineQuery ? "&" + onlineQuery : "")
        + (attempt ? "&retry=" + attempt : "")} alt="" onLoad={event => {
        if (fitImage) setOnlineSize([event.currentTarget.naturalWidth, event.currentTarget.naturalHeight]);
        setState("ready");
      }} onError={() => setState("failed")} />
      : <img key="video-cover-online" src={api.mediaUrl(file.id, "video-cover") + (onlineQuery ? "&" + onlineQuery : "")
        + (attempt ? "&retry=" + attempt : "")} alt="" onLoad={() => setState("ready")} onError={() => setState("failed")} />)}
    {status === "failed" ? <span className="media-tile-fallback">
      {kind === "video" ? <Video size={22} /> : <Image size={22} />}
      <span>{file.name}</span><small>{kind === "video" && canPreview(file)
        ? t("Play video", "播放视频") : t("Preview unavailable", "无法预览")}</small>
    </span> : <>
      {visible && status === "loading" && <span className="media-tile-status"><PreviewWait label={t("Loading preview", "正在加载预览")} /></span>}
      {kind === "video" && status === "ready" && <span className="media-play" aria-hidden="true"><Play size={20} fill="currentColor" /></span>}
    </>}
  </button>;
}

export function ChatAttachment({ message, transfer, onChanged, open, expired, upload }: {
  message: Message; transfer?: Transfer; onChanged: () => void; open: () => void; expired: boolean; upload?: Transfer;
}) {
  const file = message.attachment!;
  const workspace = useContext(WorkspaceImages);
  const fitImage = workspace !== undefined && mediaKind(file) === "image";
  const [uploadSize, setUploadSize] = useState<ImageSize>();
  const [uploadCover, setUploadCover] = useState<{ id: string; url: string }>();
  const stagingVideo = !!upload && canPreview(file) && mediaKind(file) === "video" && desktop;
  const readUploadCover = useCallback(() => api.uploadVideoCover(file.id), [file.id]);
  const { url: cachedUploadCover } = useWorkspaceImage(
    stagingVideo && workspace ? `upload-cover/${message.conversation_id}/${file.id}` : undefined,
    file.id, undefined, Infinity, 0, true, readUploadCover,
  );
  useEffect(() => {
    if (!upload || !fitImage || !canPreview(file)) return;
    let current = true;
    void api.uploadImageSize(file.id).then(size => { if (current) setUploadSize(size); }).catch(() => {});
    return () => { current = false; };
  }, [!!upload, fitImage, file.id]);
  useEffect(() => {
    if (!stagingVideo || workspace) return;
    let current = true;
    let url: string | undefined;
    void api.uploadVideoCover(file.id).then(bytes => {
      if (!current || !bytes.byteLength) return;
      url = URL.createObjectURL(new Blob([bytes], { type: "image/jpeg" }));
      setUploadCover({ id: file.id, url });
    }).catch(() => {});
    return () => { current = false; if (url) URL.revokeObjectURL(url); };
  }, [stagingVideo, !!workspace, file.id]);
  if (expired || !mediaKind(file) || !canPreview(file)) {
    return <SharedFile {...{ message, transfer, onChanged, expired, upload }} />;
  }
  const size = uploadSize ?? message.preview_size;
  const cover = cachedUploadCover ?? (uploadCover?.id === file.id ? uploadCover.url : undefined);
  return <div className="chat-media">
    {upload ? <div className="media-tile" data-ready={cover ? "" : undefined} data-fit-image={fitImage ? "" : undefined}
      style={fitImage ? thumbnailStyle(size) : undefined}>{cover ? <img src={cover} alt="" /> : <span className="media-tile-fallback">
      {mediaKind(file) === "video" ? <Video size={22} /> : <Image size={22} />}
      <span>{file.name}</span></span>}</div>
      : <MediaTile key={file.id} message={message} open={open} fitImage={fitImage} size={size} />}
    {transfer && <AttachmentDownload file={file} transfer={transfer} onChanged={onChanged} hideSave />}
  </div>;
}

export function MediaHistory({ conversation, revision, recalled, hidden, open, transfers, onChanged }: ChatMediaScope & {
  open: (message: Message) => void; transfers: Transfer[]; onChanged: () => void;
}) {
  const downloads = transfers.filter(job => job.conversation_id === conversation && job.direction === "download"
    && job.status !== "complete" && mediaKind(job.attachment));
  return <>
    {downloads.length > 0 && <details className="media-transfers">
      <summary>{t("Transfers", "文件传输")} ({downloads.length})</summary>
      <TransferList transfers={downloads} onChanged={onChanged} inChat />
    </details>}
    <MediaResults key={conversation} {...{ conversation, revision, recalled, hidden, open }} />
  </>;
}

function MediaResults({ conversation, revision, recalled, hidden, open }: ChatMediaScope & {
  open: (message: Message) => void;
}) {
  const [attempt, setAttempt] = useState(0);
  const read = useCallback((before?: number) => readAttachmentPage(
    cursor => api.files({ conversation_id: conversation, oldest_first: false }, cursor),
    true, recalled, hidden, before), [conversation, recalled, hidden]);
  const { page, failure, loading, older, loadedRevision } = usePage(read, revision + attempt, recalled, false, undefined, hidden);
  const retryOlder = page?.has_more && loadedRevision === revision + attempt;
  const now = Date.now() + useContext(ServerClockOffset);
  return <div className="chat-search-results">
    {!page && !failure && <p className="muted" role="status">{t("Loading photos and videos…", "正在加载图片和视频…")}</p>}
    {!failure && page?.items.length === 0 && <Blank icon={<Image size={25} />} title={t("No photos or videos", "暂无图片或视频")} />}
    {page && page.items.length > 0 && <div className="media-grid">{page.items.map(message =>
      fileExpired(message, now)
        ? <span className="media-tile-fallback" key={message.seq}>{message.attachment!.name}<small>{t("File expired", "文件已过期")}</small></span>
        : <MediaTile key={message.seq} message={message} open={() => open(message)} />)}</div>}
    {failure && <div className="settings-feedback">
      <p className="inline-error" role="alert">{failure}</p>
      <button className="button subtle small" type="button" disabled={loading}
        onClick={() => retryOlder ? void older() : setAttempt(value => value + 1)}>
        <RotateCcw size={15} aria-hidden />{t("Retry", "重试")}
      </button>
    </div>}
    {!failure && page?.has_more && <button className="button subtle more" disabled={loading} onClick={() => void older()}>
      {loading ? t("Loading…", "正在加载…") : t("Older photos and videos", "更早的图片和视频")}
    </button>}
  </div>;
}

export function MediaViewer({ message, conversation, revision, recalled, hidden, transfers, open, close, onChanged }: ChatMediaScope & {
  message: Message; transfers: Transfer[]; open: (message: Message) => void; close: () => void; onChanged: () => void;
}) {
  const [neighbors, setNeighbors] = useState<{ seq: number; previous?: Message; next?: Message; error?: string }>();
  const [retry, setRetry] = useState(0);
  const file = message.attachment!;
  const unavailable = message.recalled || recalled.has(message.seq) || hidden.has(message.seq);
  const current = neighbors?.seq === message.seq ? neighbors : undefined;

  useEffect(() => {
    if (unavailable) close();
  }, [unavailable, close]);

  useEffect(() => {
    if (unavailable) return;
    let active = true;
    const find = async (oldest_first: boolean) => (await readAttachmentPage(
      cursor => api.files({ conversation_id: conversation, oldest_first }, cursor),
      true, recalled, hidden, message.seq, 1)).items[0];
    void Promise.all([find(false), find(true)]).then(([previous, next]) => {
      if (active) setNeighbors({ seq: message.seq, previous, next });
    }).catch(error => { if (active) setNeighbors({ seq: message.seq, error: errorMessage(error) }); });
    return () => { active = false; };
  }, [conversation, message.seq, revision, recalled, hidden, unavailable, retry]);

  function stillVisible(item?: Message) {
    return item && !recalled.has(item.seq) && !hidden.has(item.seq) ? item : undefined;
  }
  const previous = stillVisible(current?.previous);
  const next = stillVisible(current?.next);
  const transfer = transfers.find(job => job.direction === "download" && job.attachment.id === file.id);
  const now = Date.now() + useContext(ServerClockOffset);
  const expired = !message.local_file && (transfer?.status === "expired"
    || (transfer?.status !== "complete" && fileExpired(message, now)));

  return <Dialog title={t("Photo and video preview", "图片和视频预览")} className="media-viewer" close={close} onKeyDown={event => {
    if (event.defaultPrevented || (event.target instanceof Element && event.target.closest("video, input, .media-viewer-stage"))) return;
    const item = event.key === "ArrowLeft" ? previous : event.key === "ArrowRight" ? next : undefined;
    if (item && !unavailable) { event.preventDefault(); open(item); }
  }}>
    {unavailable ? <p className="inline-error" role="alert">{t("Attachment unavailable.", "附件已不可用。")}</p> :
      expired ? <p className="inline-error" role="alert">{t("File expired. Ask the sender to resend it.", "文件已过期，请联系发送者重发。")}</p> : <>
      <ViewerMedia key={"preview:" + file.id} file={file} />
      <div className="media-viewer-footer">
        <strong title={file.name}>{file.name}</strong>
        <div className="media-nav">
          <button className="icon-button" type="button" title={t("Previous media", "上一项")} aria-label={t("Previous media", "上一项")}
            disabled={!previous} onClick={() => { if (previous) open(previous); }}><ChevronLeft size={20} /></button>
          <button className="icon-button" type="button" title={t("Next media", "下一项")} aria-label={t("Next media", "下一项")}
            disabled={!next} onClick={() => { if (next) open(next); }}><ChevronRight size={20} /></button>
        </div>
      </div>
      {current?.error && <div className="media-viewer-error"><p className="inline-error" role="alert">{errorMessage(current.error)}</p>
        <button className="button subtle small" type="button" onClick={() => { setNeighbors(undefined); setRetry(value => value + 1); }}>
          <RotateCcw size={15} />{t("Reload photos and videos", "重新加载图片和视频")}{" "}</button>
      </div>}
      <AttachmentDownload key={"download:" + file.id} {...{ file, transfer, onChanged }} ready={message.local_file} />
    </>}
  </Dialog>;
}

function ViewerMedia({ file }: { file: Attachment }) {
  const supported = canPreview(file);
  const video = mediaKind(file) === "video";
  const [state, setState] = useState<PreviewState>(supported ? "loading" : "failed");
  const [attempt, setAttempt] = useState(0);
  const [zoom, setZoom] = useState(100);

  return <>
    <div className="media-viewer-stage" data-ready={state === "ready" ? "" : undefined}
      tabIndex={zoom > 100 ? 0 : undefined} aria-label={zoom > 100 ? t("Pan zoomed image", "拖动放大的图片") : undefined}>
      {!video && supported && state !== "failed" && <img className="media-viewer-thumbnail" alt="" aria-hidden="true"
        src={api.mediaUrl(file.id, "cached-thumbnail")} />}
      {state !== "failed" && (video
        ? <video key={attempt} src={api.mediaUrl(file.id)} controls={state === "ready" || !desktop} controlsList="nodownload noremoteplayback"
          playsInline preload="auto" disablePictureInPicture aria-label={file.name}
          onLoadedData={() => setState("ready")} onError={() => setState("failed")} />
        : <div className="media-viewer-image" style={{ width: zoom + "%", height: zoom + "%" }}>
          <img key={attempt} src={api.mediaUrl(file.id)} alt={file.name}
            onLoad={() => setState("ready")} onError={() => { setZoom(100); setState("failed"); }} />
        </div>)}
      {state === "loading" && (!video || desktop) && <span className="media-tile-status"><PreviewWait overlay label={t("Loading preview", "正在加载预览")} /></span>}
      {state === "failed" && <div className="media-viewer-placeholder">
        <p role="status">{t("Preview unavailable", "无法预览")}</p>
        {supported && <button className="button subtle small" type="button" onClick={() => {
          setState("loading"); setAttempt(value => value + 1);
        }}><RotateCcw size={15} />{t("Retry preview", "重试预览")}</button>}
      </div>}
    </div>
    {!video && state === "ready" && <label className="media-zoom">{t("Zoom", "缩放")}{" "}<input type="range" min={100} max={300} step={25} value={zoom} onChange={event => setZoom(Number(event.target.value))} />
      <span>{zoom}%</span>
    </label>}
  </>;
}
