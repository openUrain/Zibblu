import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  ChevronLeft,
  ChevronRight,
  Copy,
  Download,
  LoaderCircle,
  Maximize,
  Minimize,
  Pen,
  RotateCcw,
  RotateCw,
  Scissors,
  Shrink,
  X,
} from "./icons";
import { useCallback, useEffect, useRef, useState } from "react";
import type { CSSProperties, KeyboardEvent, PointerEvent, ReactNode } from "react";
import { api, errorMessage } from "./api";
import type { ForwardTarget, ViewerSelection } from "./api";
import { Dialog } from "./common";
import { decimalSize } from "./file-labels";
import { createEmptyAnnotationDoc, exportAnnotatedImage } from "./image-annotator";
import { ImageAnnotationOverlay, ImageAnnotator } from "./image-annotator-view";
import { t } from "./locale";
import { MediaForwardPicker } from "./media-forward-picker";
import { MediaSplitButton } from "./media-split-button";
import type { ResolvedForwardAttempt } from "./media-forward-picker";
import type {
  ImageAnnotationDoc,
  AudioExportFormat,
  VideoProbeInfo,
  VideoEditPlan,
  ViewTransform,
} from "./media-viewer-types";
import { PreviewWait } from "./preview-wait";
import { useVideoExport } from "./use-video-export";
import { CLIP_MIN, editFrameRate } from "./video-trimmer";
import { VideoExportBar, VideoSequencePreview, VideoTrimmer } from "./video-trimmer-view";
import { WindowControls, WindowDrag, windows } from "./window-chrome";

type Point = { x: number; y: number };
type View = Point & { scale?: number; turn: number };
type Size = { width: number; height: number };
type CloseGuard = {
  busy: boolean;
  needsConfirm: () => boolean;
  promptClose: () => void;
};
const centered: View = { x: 0, y: 0, turn: 0 };
const empty: Size = { width: 0, height: 0 };
const appWindow = getCurrentWindow();

function editedFileName(originalName: string, kind: "image" | "video", ext: string): string {
  const dot = originalName.lastIndexOf(".");
  const stem = (dot > 0 ? originalName.slice(0, dot) : originalName).trim() || (kind === "image" ? "image" : "video");
  const suffix = kind === "image" ? "_annotated" : "_trimmed";
  return `${stem}${suffix}.${ext}`;
}

function DiscardEdits({ kind, keep, discard, switching = false, exporting = false }: {
  kind: ViewerSelection["media_kind"]; keep: () => void; discard: () => void; switching?: boolean; exporting?: boolean;
}) {
  const initial = useRef<HTMLButtonElement>(null);
  useEffect(() => { initial.current?.focus({ preventScroll: true }); }, []);
  return <Dialog title={exporting ? t("Stop exporting?", "停止导出？") : t("Discard edits?", "放弃编辑？")}
    className="viewer-discard" close={keep} dismissOnBackdrop>
    <p className="viewer-dialog-copy">{exporting
      ? t("Closing stops the export and discards this edit.", "关闭会停止导出，并丢弃当前剪辑。")
      : kind === "image" ? t("The annotations will be lost. The original will stay intact.", "当前标注会丢失，原图保留。")
        : t("The edit will be lost. The original will stay intact.", "当前剪辑会丢失，原视频保留。")}</p>
    <div className="viewer-dialog-actions">
      <button ref={initial} type="button" className="button subtle" onClick={keep}>
        {exporting ? t("Keep exporting", "继续导出") : t("Keep editing", "继续编辑")}
      </button>
      <button type="button" className="button danger" onClick={discard}>
        {exporting ? t("Stop and close", "停止并关闭") : switching ? t("Discard and open", "放弃并打开") : t("Discard edits", "放弃编辑")}
      </button>
    </div>
  </Dialog>;
}

export function ImageViewer() {
  const openedAt = useRef<number | undefined>(undefined);
  const [selection, setSelection] = useState<ViewerSelection & { previewStart: number }>();
  const [failure, setFailure] = useState("");
  const [fullscreen, setFullscreen] = useState(false);
  const generation = useRef(0);
  const closeGuardRef = useRef<CloseGuard | undefined>(undefined);
  const bypassCloseGuardRef = useRef(false);
  const [question, setQuestion] = useState<{ request: string; id: string }>();
  const [switchFailed, setSwitchFailed] = useState(false);
  const switching = useRef(false);
  const handled = useRef<string | undefined>(undefined);

  const registerCloseGuard = useCallback((guard: CloseGuard | undefined) => {
    closeGuardRef.current = guard;
  }, []);

  const forceCloseWindow = useCallback(() => {
    bypassCloseGuardRef.current = true;
    void appWindow.destroy().catch(error => {
      bypassCloseGuardRef.current = false;
      setFailure(errorMessage(error));
    });
  }, []);

  const requestClose = useCallback(() => {
    const guard = closeGuardRef.current;
    if (guard && guard.needsConfirm()) {
      guard.promptClose();
      return;
    }
    forceCloseWindow();
  }, [forceCloseWindow]);

  const refresh = useCallback(async () => {
    if (switching.current) return;
    const request = ++generation.current;
    // A lazy component may render well before React commits it. Start the
    // budget with the first actual native request, not the speculative render.
    const start = openedAt.current ??= performance.now();
    try {
      const selected = await invoke<ViewerSelection>("image_viewer_selection");
      if (generation.current === request) {
        const now = performance.now();
        setSelection(previous => ({
          ...selected,
          previewStart: !previous ? start : previous.file.id === selected.file.id ? previous.previewStart : now,
        }));
        setFailure("");
      }
    } catch (error) {
      if (generation.current === request) {
        setSelection(undefined);
        setFailure(errorMessage(error));
        forceCloseWindow();
      }
    }
  }, [forceCloseWindow]);

  // A chat can request a different item even while this window is editing.
  // Use the same guard as closing or stepping. Only native code can promote
  // the requested item to the active selection.
  const answerSwitch = useCallback(async (request: string, id: string, accept: boolean) => {
    if (switching.current) return;
    switching.current = true;
    generation.current++;
    setQuestion(undefined);
    setSwitchFailed(false);
    try {
      await invoke("viewer_answer_switch", { id, request, accept });
    } catch {
      if (accept) setSwitchFailed(true);
    } finally {
      switching.current = false;
      await refresh();
    }
  }, [refresh]);

  const requested = selection?.switch_request;
  const currentId = selection?.file.id;
  useEffect(() => {
    if (!requested || !currentId) {
      setQuestion(undefined);
      return;
    }
    if (handled.current === requested) return;
    handled.current = requested;
    const guard = closeGuardRef.current;
    if (!guard || guard.busy || document.querySelector("dialog[open]")) {
      void answerSwitch(requested, currentId, false);
    } else if (guard.needsConfirm()) {
      setQuestion({ request: requested, id: currentId });
    } else {
      void answerSwitch(requested, currentId, true);
    }
  }, [requested, currentId, answerSwitch]);

  useEffect(() => {
    if (!switchFailed) return;
    const timer = window.setTimeout(() => setSwitchFailed(false), 3500);
    return () => window.clearTimeout(timer);
  }, [switchFailed]);

  useEffect(() => {
    void refresh();
    const stop = appWindow.listen("media-open-requested", () => void refresh());
    const timer = globalThis.setInterval(refresh, 750);
    return () => {
      globalThis.clearInterval(timer);
      void stop.then(unlisten => unlisten());
      generation.current++;
    };
  }, [refresh]);

  useEffect(() => {
    const unlisten = appWindow.onCloseRequested(event => {
      if (bypassCloseGuardRef.current) return;
      if (switching.current || document.querySelector("dialog.viewer-discard[open]")) {
        event.preventDefault();
        return;
      }
      const guard = closeGuardRef.current;
      if (guard && guard.needsConfirm()) {
        event.preventDefault();
        guard.promptClose();
      }
    });
    return () => {
      void unlisten.then(stop => stop());
    };
  }, []);

  const changeFullscreen = useCallback(async (value: boolean) => {
    await appWindow.setFullscreen(value);
    setFullscreen(value);
  }, []);
  useEffect(() => {
    function escape(event: globalThis.KeyboardEvent) {
      if (event.key !== "Escape" || event.defaultPrevented || event.isComposing || document.querySelector("dialog[open]")) return;
      event.preventDefault();
      void appWindow.isFullscreen().then(active => {
        if (active) return changeFullscreen(false);
        requestClose();
        return undefined;
      }).catch(error => {
        setSelection(undefined);
        setFailure(errorMessage(error));
      });
    }
    document.addEventListener("keydown", escape);
    return () => document.removeEventListener("keydown", escape);
  }, [changeFullscreen, requestClose]);

  return <main className="image-viewer" aria-label={t("Media viewer", "媒体查看器")}>
    {selection ? (selection.media_kind === "video"
      ? <VideoCanvas key={selection.file.id} {...selection} {...{ refresh, fullscreen, changeFullscreen, registerCloseGuard, forceCloseWindow }} />
      : <ImageCanvas key={selection.file.id} {...selection} {...{ refresh, fullscreen, changeFullscreen, registerCloseGuard, forceCloseWindow }} />)
      : <><ViewerToolbar fullscreen={fullscreen} /><div className="image-viewer-note" role={failure ? "alert" : "status"}>
        {failure || <PreviewWait label={t("Loading media", "正在加载媒体")} />}
      </div></>}
    {selection && (failure || switchFailed) && <div className="image-action-status" role="alert">
      {failure || t("Couldn’t open that item.", "暂时无法打开该文件。")}
    </div>}
    {question && selection && <DiscardEdits kind={selection.media_kind} switching
      keep={() => void answerSwitch(question.request, question.id, false)}
      discard={() => void answerSwitch(question.request, question.id, true)} />}
  </main>;
}

function ViewerToolbar({ fullscreen, children }: { fullscreen: boolean; children?: ReactNode }) {
  return <header className="image-toolbar">
    {fullscreen ? <div /> : <WindowDrag />}
    <div className="image-tools" role="group" aria-label={t("Media controls", "媒体控件")}>{children}</div>
    <div className="image-window-end">
      {!fullscreen && windows && <><WindowDrag /><WindowControls /></>}
    </div>
  </header>;
}

function tool(label: string, icon: ReactNode, action: () => void, disabled = false, pressed?: boolean, shortcut?: string) {
  return <button type="button" className="icon-button"
    title={shortcut ? `${label} (${shortcut.replace("Control+", "Ctrl+")})` : label}
    aria-label={label} aria-pressed={pressed} aria-keyshortcuts={shortcut}
    onClick={action} disabled={disabled}>{icon}</button>;
}

function handlesOwnKeys(event: KeyboardEvent) {
  return event.defaultPrevented || event.nativeEvent.isComposing ||
    (event.target instanceof Element && !!event.target.closest("dialog, .media-split-button, input, textarea, select"));
}

function ViewerStatus({ error, status, saving }: { error?: string; status: string; saving: boolean }) {
  const [hidden, setHidden] = useState(false);
  useEffect(() => {
    setHidden(false);
    if (error || !status || saving) return;
    const timer = window.setTimeout(() => setHidden(true), 2500);
    return () => window.clearTimeout(timer);
  }, [error, status, saving]);
  if (!error && (hidden || !status)) return null;
  return <div className="image-action-status" role={error ? "alert" : "status"}>{error || status}</div>;
}

function ViewerSplitSendButton({
  disabled,
  busy,
  onSendCurrent,
  onOpenForward,
}: {
  disabled: boolean;
  busy: boolean;
  onSendCurrent: () => void;
  onOpenForward: () => void;
}) {
  return <MediaSplitButton className="viewer-split-send"
    label={t("Send to current chat", "发送到当前会话")} menuLabel={t("Send options", "发送选项")}
    disabled={disabled || busy} run={onSendCurrent}
    choices={[{ label: t("Forward", "转发"), run: onOpenForward }]}>
    {busy && <LoaderCircle className="preview-spinner" size={14} aria-hidden />}
    <span>{t("Send", "发送")}</span>
  </MediaSplitButton>;
}

type CanvasSharedProps = ViewerSelection & {
  previewStart: number;
  refresh: () => Promise<void>;
  fullscreen: boolean;
  changeFullscreen: (value: boolean) => Promise<void>;
  registerCloseGuard: (guard: CloseGuard | undefined) => void;
  forceCloseWindow: () => void;
};

function ImageCanvas({
  conversation_id,
  file,
  previewStart,
  previous,
  next,
  download,
  draft,
  refresh,
  fullscreen,
  changeFullscreen,
  registerCloseGuard,
  forceCloseWindow,
}: CanvasSharedProps) {
  const stage = useRef<HTMLDivElement>(null);
  const imageRef = useRef<HTMLImageElement>(null);
  const drag = useRef<(Point & { id: number }) | undefined>(undefined);
  const annotatorSnapshotRef = useRef<ImageAnnotationDoc | null>(null);
  const cachedExportRef = useRef<{ bytes: Uint8Array; fileName: string } | null>(null);
  const pendingCurrentSendRef = useRef<{ key: string; batchId: string; target: ForwardTarget } | null>(null);
  const [viewport, setViewport] = useState<Size>(empty);
  const [image, setImage] = useState<Size>(empty);
  const [view, setView] = useState<View>(centered);
  const [attempt, setAttempt] = useState(0);
  const [loaded, setLoaded] = useState(false);
  const [failed, setFailed] = useState(false);
  const [notice, setNotice] = useState("");
  const [actionError, setActionError] = useState("");
  const [requestedSave, setRequestedSave] = useState(false);
  const [busy, setBusy] = useState(false);
  const [annotating, setAnnotating] = useState(false);
  const [pendingImageEdit, setPendingImageEdit] = useState(false);
  const [annotationDoc, setAnnotationDoc] = useState<ImageAnnotationDoc | null>(null);
  const [pendingDiscardAction, setPendingDiscardAction] = useState<(() => void) | null>(null);
  const [forwardOpen, setForwardOpen] = useState(false);
  const [sendingMedia, setSendingMedia] = useState(false);

  const hasUnsentEdits = Boolean(annotationDoc && annotationDoc.items.length > 0);
  const dirtyInAnnotator = annotating && JSON.stringify(annotationDoc) !== JSON.stringify(annotatorSnapshotRef.current);
  useEffect(() => {
    if (!annotating) stage.current?.focus({ preventScroll: true });
  }, [annotating]);

  useEffect(() => {
    cachedExportRef.current = null;
    pendingCurrentSendRef.current = null;
  }, [annotationDoc]);

  useEffect(() => {
    registerCloseGuard({
      busy: busy || sendingMedia || forwardOpen,
      needsConfirm: () => dirtyInAnnotator || pendingImageEdit || hasUnsentEdits,
      promptClose: () => {
        setPendingDiscardAction(() => () => {
          setAnnotationDoc(null);
          setAnnotating(false);
          setForwardOpen(false);
          forceCloseWindow();
        });
      },
    });
    return () => registerCloseGuard(undefined);
  }, [busy, sendingMedia, forwardOpen, dirtyInAnnotator, pendingImageEdit, forceCloseWindow, hasUnsentEdits, registerCloseGuard]);

  useEffect(() => {
    const element = stage.current!;
    const observer = new ResizeObserver(() => {
      setViewport({ width: element.clientWidth, height: element.clientHeight });
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  const dimensions = useCallback((turn: number) => turn % 2
    ? { width: image.height, height: image.width } : image, [image]);
  const fit = useCallback((turn: number) => {
    const { width, height } = dimensions(turn);
    return width && height && viewport.width && viewport.height
      ? Math.min(viewport.width / width, viewport.height / height) : 1;
  }, [dimensions, viewport]);
  const clamp = useCallback((current: View) => {
    const size = dimensions(current.turn);
    const scale = current.scale ?? fit(current.turn);
    const x = Math.max(0, (size.width * scale - viewport.width) / 2);
    const y = Math.max(0, (size.height * scale - viewport.height) / 2);
    return { ...current, x: Math.max(-x, Math.min(x, current.x)), y: Math.max(-y, Math.min(y, current.y)) };
  }, [dimensions, fit, viewport]);
  const zoom = useCallback((point: Point, factor: number) => {
    setView(current => {
      const fitted = fit(current.turn);
      const previous = current.scale ?? fitted;
      const scale = Math.max(Math.min(fitted, 0.25), Math.min(Math.max(8, fitted), previous * factor));
      const offset = clamp(current);
      const ratio = scale / previous;
      return clamp({ ...current, scale, x: point.x - (point.x - offset.x) * ratio, y: point.y - (point.y - offset.y) * ratio });
    });
  }, [clamp, fit]);

  useEffect(() => {
    const element = stage.current!;
    function wheel(event: WheelEvent) {
      event.preventDefault();
      if (!loaded) return;
      const rect = element.getBoundingClientRect();
      const step = event.deltaMode === WheelEvent.DOM_DELTA_LINE ? 16
        : event.deltaMode === WheelEvent.DOM_DELTA_PAGE ? rect.height : 1;
      zoom({ x: event.clientX - rect.left - rect.width / 2, y: event.clientY - rect.top - rect.height / 2 },
        Math.exp(-event.deltaY * step / 500));
    }
    element.addEventListener("wheel", wheel, { passive: false });
    return () => element.removeEventListener("wheel", wheel);
  }, [loaded, zoom]);

  const setScale = (scale?: number) => setView(current => ({ ...current, x: 0, y: 0, scale }));
  const transform = clamp(view);
  const scale = view.scale ?? fit(view.turn);
  const size = dimensions(view.turn);
  const pannable = loaded && (size.width * scale > viewport.width || size.height * scale > viewport.height);
  const viewTransform: ViewTransform = { x: transform.x, y: transform.y, scale, turn: view.turn };

  async function operate(action: () => Promise<void>) {
    setActionError("");
    setNotice("");
    try { await action(); }
    catch (error) { setActionError(errorMessage(error)); }
  }
  async function performStep(forward: boolean) {
    if (busy || !(forward ? next : previous)) return;
    setBusy(true);
    await operate(async () => {
      await invoke("image_viewer_step", { id: file.id, forward });
      await refresh();
    });
    setBusy(false);
  }
  function step(forward: boolean) {
    if (busy || sendingMedia || !(forward ? next : previous)) return;
    if (dirtyInAnnotator || pendingImageEdit || hasUnsentEdits) {
      setPendingDiscardAction(() => () => {
        setAnnotationDoc(null);
        setAnnotating(false);
        void performStep(forward);
      });
      return;
    }
    void performStep(forward);
  }
  async function copy() {
    if (busy || !loaded) return;
    setBusy(true);
    await operate(async () => {
      await invoke("copy_viewer_image", { id: file.id });
      setNotice(t("Image copied", "已复制图片"));
    });
    setBusy(false);
  }
  async function save() {
    if (busy) return;
    setBusy(true);
    await operate(async () => {
      if (hasUnsentEdits && annotationDoc && imageRef.current) {
        const edited = await exportAnnotatedImage(imageRef.current, annotationDoc);
        if (await api.viewerSaveEditedImage(file.id, edited.bytes)) setNotice(t("Edited copy saved", "已保存编辑副本"));
        return;
      }
      const transfer = await api.save(file.id);
      if (transfer) {
        setRequestedSave(true);
        await refresh();
      }
    });
    setBusy(false);
  }
  function enterAnnotator() {
    if (!loaded || failed || draft || sendingMedia || image.width <= 0 || image.height <= 0) return;
    const base = annotationDoc ?? createEmptyAnnotationDoc(image.width, image.height);
    annotatorSnapshotRef.current = structuredClone(base);
    setAnnotationDoc(base);
    setAnnotating(true);
  }
  function exitAnnotator() {
    if (dirtyInAnnotator || pendingImageEdit) {
      setPendingDiscardAction(() => () => {
        const snapshot = annotatorSnapshotRef.current;
        setAnnotationDoc(snapshot && snapshot.items.length > 0 ? snapshot : null);
        setAnnotating(false);
      });
      return;
    }
    const snapshot = annotatorSnapshotRef.current;
    setAnnotationDoc(snapshot && snapshot.items.length > 0 ? snapshot : null);
    setAnnotating(false);
  }

  async function executeSendBatch(batchId: string, targets: ForwardTarget[]): Promise<ResolvedForwardAttempt> {
    if (!hasUnsentEdits || !annotationDoc) {
      const items = await api.viewerSendUnedited(file.id, batchId, targets);
      return { batchId, items };
    }
    const imgEl = imageRef.current;
    if (!imgEl) {
      throw new Error(t("Image is not loaded yet", "图片尚未加载完成"));
    }
    let exported = cachedExportRef.current;
    if (!exported) {
      const result = await exportAnnotatedImage(imgEl, annotationDoc);
      exported = {
        bytes: result.bytes,
        fileName: editedFileName(file.name, "image", result.ext),
      };
      cachedExportRef.current = exported;
    }
    const items = await api.viewerSendAnnotatedImage(
      file.id,
      batchId,
      targets,
      exported.fileName,
      exported.bytes,
    );
    return { batchId, items };
  }

  async function sendCurrentChat() {
    if (sendingMedia || annotating || !loaded || failed || draft) return;
    setActionError("");
    setNotice("");
    setSendingMedia(true);
    try {
      const sendKey = `${file.id}:${hasUnsentEdits ? "edited" : "orig"}`;
      if (!pendingCurrentSendRef.current || pendingCurrentSendRef.current.key !== sendKey) {
        pendingCurrentSendRef.current = {
          key: sendKey,
          batchId: crypto.randomUUID(),
          target: { conversation_id, attachment_id: crypto.randomUUID() },
        };
      }
      const { batchId, target } = pendingCurrentSendRef.current;
      const res = await executeSendBatch(batchId, [target]);
      const failedItem = res.items.find(item => item.status === "failed");
      if (failedItem) {
        throw new Error(failedItem.error || t("Could not send media", "发送失败"));
      }
      pendingCurrentSendRef.current = null;
      forceCloseWindow();
    } catch (error) {
      setActionError(errorMessage(error));
    } finally {
      setSendingMedia(false);
    }
  }

  const full = () => operate(() => changeFullscreen(!fullscreen));
  function keys(event: KeyboardEvent) {
    if (annotating || forwardOpen || handlesOwnKeys(event)) return;
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "s" && !event.shiftKey) {
      event.preventDefault();
      if (!draft && !saving && !sendingMedia) void save();
    } else if (windows && event.ctrlKey && event.key.toLowerCase() === "c") {
      event.preventDefault();
      void copy();
    } else if (event.target === stage.current && event.shiftKey && pannable && event.key.startsWith("Arrow")) {
      const x = event.key === "ArrowLeft" ? 32 : event.key === "ArrowRight" ? -32 : 0;
      const y = event.key === "ArrowUp" ? 32 : event.key === "ArrowDown" ? -32 : 0;
      setView(current => clamp({ ...current, x: current.x + x, y: current.y + y }));
      event.preventDefault();
    } else if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
      event.preventDefault();
      step(event.key === "ArrowRight");
    } else if (event.target === stage.current && ["+", "=", "-"].includes(event.key)) {
      event.preventDefault();
      zoom({ x: 0, y: 0 }, event.key === "-" ? 0.8 : 1.25);
    }
  }
  function pointerDown(event: PointerEvent<HTMLDivElement>) {
    if (!pannable || event.button !== 0 || (event.target instanceof Element && event.target.closest("button"))) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    drag.current = { id: event.pointerId, x: event.clientX, y: event.clientY };
  }
  function pointerMove(event: PointerEvent<HTMLDivElement>) {
    const start = drag.current;
    if (!start || start.id !== event.pointerId) return;
    const x = event.clientX - start.x;
    const y = event.clientY - start.y;
    drag.current = { id: start.id, x: event.clientX, y: event.clientY };
    setView(current => {
      const offset = clamp(current);
      return clamp({ ...current, x: offset.x + x, y: offset.y + y });
    });
  }

  const saving = requestedSave && (download?.status === "running" || download?.status === "queued");
  const saveError = requestedSave && download && ["expired", "failed", "paused"].includes(download.status)
    ? (download.error ? errorMessage(download.error) : t("The image could not be saved. Try again.", "无法保存图片，请重试。")) : "";
  const saveStatus = saving ? t("Saving image…", "正在保存图片…") : requestedSave && download?.status === "complete" ? t("Image saved", "图片已保存") : "";
  return <div className="image-canvas" onKeyDown={keys}>
    <ViewerToolbar fullscreen={fullscreen}>
      <div>
        {tool(t("Previous media", "上一项"), <ChevronLeft size={18} />, () => step(false), busy || sendingMedia || !previous)}
        {tool(t("Next media", "下一项"), <ChevronRight size={18} />, () => step(true), busy || sendingMedia || !next)}
      </div>
      <div>
        {tool(t("Fit to window", "适应窗口"), <Shrink size={18} />, () => setScale(), !loaded, view.scale === undefined)}
        {tool(t("Original size", "原始大小"), <span aria-hidden>1:1</span>, () => setScale(1), !loaded, view.scale === 1)}
        {tool(t("Rotate clockwise", "顺时针旋转"), <RotateCw size={18} />, () => {
          setView(current => ({ ...current, x: 0, y: 0, turn: (current.turn + 1) % 4 }));
        }, !loaded)}
      </div>
      <div>
        {!draft && tool(t("Annotate image", "标注图片"), <Pen size={18} />, () => {
          if (annotating) exitAnnotator();
          else enterAnnotator();
        }, !loaded || failed || busy || sendingMedia, annotating || hasUnsentEdits)}
        {windows && tool(hasUnsentEdits || annotating ? t("Copy original image", "复制原图") : t("Copy image", "复制图片"),
          <Copy size={18} />, () => void copy(), !loaded || busy, undefined, annotating ? undefined : "Control+C")}
        {!draft && tool(hasUnsentEdits ? t("Save edited copy", "保存编辑副本") : t("Save image", "保存图片"),
          <Download size={18} />, () => void save(), busy || saving || sendingMedia || annotating, undefined,
          annotating ? undefined : "Control+S")}
        {tool(fullscreen ? t("Exit full screen", "退出全屏") : t("Full screen", "全屏"), fullscreen ? <Minimize size={18} /> : <Maximize size={18} />, () => void full())}
      </div>
      {!draft && (
        <div>
          <ViewerSplitSendButton
            disabled={!loaded || failed || annotating || busy}
            busy={sendingMedia}
            onSendCurrent={() => void sendCurrentChat()}
            onOpenForward={() => setForwardOpen(true)}
          />
        </div>
      )}
    </ViewerToolbar>
    <div ref={stage} className="image-stage" tabIndex={0} aria-label={file.name}
      data-ready={loaded || undefined} data-pannable={pannable || undefined}
      onPointerDown={pointerDown} onPointerMove={pointerMove} onLostPointerCapture={() => { drag.current = undefined; }}
      onDoubleClick={event => {
        if (!annotating && loaded && event.target instanceof Element && !event.target.closest("button")) {
          setScale(view.scale === 1 ? undefined : 1);
        }
      }}>
      {!loaded && !failed && <img className="image-stage-thumbnail" aria-hidden alt="" draggable={false}
        src={draft ? api.draftMediaUrl(file.id, "thumbnail") : api.mediaUrl(file.id, "cached-thumbnail")} onError={event => { event.currentTarget.hidden = true; }} />}
      {!failed && <img ref={imageRef} key={attempt} className="image-stage-original" draggable={false} alt={file.name}
        crossOrigin={windows ? "anonymous" : undefined}
        style={{
          visibility: loaded ? "visible" : "hidden",
          transform: `translate(-50%, -50%) translate(${transform.x}px, ${transform.y}px) rotate(${view.turn * 90}deg) scale(${scale})`,
        }}
        src={(draft ? api.draftMediaUrl(file.id) : api.mediaUrl(file.id)) + (attempt ? "?original&retry=" + attempt : "")}
        onLoad={event => {
          const { naturalWidth: width, naturalHeight: height } = event.currentTarget;
          setImage({ width, height });
          setLoaded(true);
        }}
        onError={() => { setLoaded(false); setFailed(true); }} />}
      {loaded && !failed && !annotating && annotationDoc && annotationDoc.items.length > 0 && (
        <ImageAnnotationOverlay
          naturalWidth={image.width}
          naturalHeight={image.height}
          viewTransform={viewTransform}
          stageRect={viewport}
          doc={annotationDoc}
        />
      )}
      {loaded && !failed && annotating && annotationDoc && (
        <ImageAnnotator
          imageElement={imageRef.current}
          naturalWidth={image.width}
          naturalHeight={image.height}
          viewTransform={viewTransform}
          stageRect={viewport}
          editing={annotating}
          doc={annotationDoc}
          onChange={setAnnotationDoc}
          onComplete={doc => {
            setAnnotationDoc(doc.items.length > 0 ? doc : null);
            setAnnotating(false);
          }}
          onRequestExit={exitAnnotator}
          onPendingEditChange={setPendingImageEdit}
        />
      )}
      {!loaded && <div className="image-viewer-note">
        {failed ? <><p role="alert">{t("Image unavailable.", "图片不可用。")}</p>
          <button type="button" className="button subtle small" onClick={() => {
            setAttempt(value => value + 1);
            setFailed(false);
          }}><RotateCcw size={16} />{t("Retry preview", "重试预览")}</button></>
          : <PreviewWait since={attempt ? undefined : previewStart} overlay label={t("Loading image", "正在加载图片")} />}
      </div>}
      <ViewerStatus error={actionError || saveError} status={notice || saveStatus} saving={saving} />
    </div>
    <MediaForwardPicker
      open={forwardOpen}
      submitting={sendingMedia}
      onClose={() => setForwardOpen(false)}
      onConfirm={async (batchId, targets) => {
        setSendingMedia(true);
        try {
          const res = await executeSendBatch(batchId, targets);
          if (!res.items.some(item => item.status === "failed")) {
            forceCloseWindow();
          }
          return res;
        } finally {
          setSendingMedia(false);
        }
      }}
      onRetryFailed={async (batchId, fullTargets) => {
        setSendingMedia(true);
        try {
          return await executeSendBatch(batchId, fullTargets);
        } finally {
          setSendingMedia(false);
        }
      }}
      onDoneAfterPartial={() => forceCloseWindow()}
    />
    {pendingDiscardAction && <DiscardEdits kind="image"
      keep={() => setPendingDiscardAction(null)}
      discard={() => { setPendingDiscardAction(null); pendingDiscardAction(); }} />}
  </div>;
}

function VideoCanvas({
  conversation_id,
  file,
  previewStart,
  previous,
  next,
  download,
  video,
  draft,
  refresh,
  fullscreen,
  changeFullscreen,
  registerCloseGuard,
  forceCloseWindow,
}: CanvasSharedProps) {
  const videoRef = useRef<HTMLVideoElement>(null);
  const stage = useRef<HTMLDivElement>(null);
  const resumeState = useRef<{ time: number; play: boolean } | null>(null);
  const prevHasOriginal = useRef(Boolean(video?.has_local_original));
  const pendingCurrentSendRef = useRef<{ key: string; batchId: string; target: ForwardTarget } | null>(null);
  const [sourceRevision, setSourceRevision] = useState(0);
  const [loaded, setLoaded] = useState(false);
  const [failed, setFailed] = useState(false);
  const [notice, setNotice] = useState("");
  const [actionError, setActionError] = useState("");
  const [requestedSave, setRequestedSave] = useState(false);
  const [startingOriginal, setStartingOriginal] = useState(false);
  const [busy, setBusy] = useState(false);

  const [trimming, setTrimming] = useState(false);
  useEffect(() => {
    if (!trimming) stage.current?.focus({ preventScroll: true });
  }, [trimming]);
  const [pendingVideoEdit, setPendingVideoEdit] = useState(false);
  const [previewHeight, setPreviewHeight] = useState(58);
  const [loadingTrimAssets, setLoadingTrimAssets] = useState(false);
  const [probe, setProbe] = useState<VideoProbeInfo | null>(null);
  const [thumbnails, setThumbnails] = useState<string[]>([]);
  const [trimPlan, setTrimPlan] = useState<VideoEditPlan | null>(null);
  const [peaks, setPeaks] = useState<number[]>();
  const [confirmOriginalDownload, setConfirmOriginalDownload] = useState(false);
  const [pendingOpenTrimmer, setPendingOpenTrimmer] = useState(false);
  const [pendingDiscardAction, setPendingDiscardAction] = useState<(() => void) | null>(null);
  const exporter = useVideoExport(file.id);
  const [confirmingCancelExport, setConfirmingCancelExport] = useState(false);
  const [forwardOpen, setForwardOpen] = useState(false);
  const [sendingMedia, setSendingMedia] = useState(false);

  const hasOriginal = Boolean(video?.has_local_original);
  const origDownload = video?.original_download;
  const origDownloading = startingOriginal
    || origDownload?.status === "downloading"
    || origDownload?.status === "verifying";
  const exportRunning = exporter.active;
  const hasUnsentEdits = trimPlan !== null;
  const [workingPlan, setWorkingPlan] = useState<VideoEditPlan | null>(null);
  const outputPlan = trimming ? workingPlan : trimPlan;
  const busyExport = useRef(false);

  useEffect(() => {
    if (!exportRunning) setConfirmingCancelExport(false);
  }, [exportRunning]);

  useEffect(() => {
    if (!trimming) return;
    // Native owns the previous bounds and preserves any manual resize.
    // A refused OS resize still leaves the compact editor fully usable.
    void invoke("viewer_set_editing", { id: file.id, editing: true }).catch(() => {});
    return () => { void invoke("viewer_set_editing", { id: file.id, editing: false }).catch(() => {}); };
  }, [file.id, trimming]);

  useEffect(() => {
    if (!trimming || !probe?.has_audio || peaks) return;
    let stale = false;
    void api.viewerVideoPeaks(file.id).then(values => {
      if (!stale) setPeaks(values);
    }).catch(() => {
      if (!stale) setPeaks([]);
    });
    return () => { stale = true; };
  }, [file.id, trimming, probe, peaks]);

  const openTrimmer = useCallback(async () => {
    setActionError("");
    setNotice("");
    setPendingOpenTrimmer(false);
    videoRef.current?.pause();
    setWorkingPlan(null);
    setTrimming(true);
    setLoadingTrimAssets(!probe);
    try {
      // The time ruler and transport can be used before the strip is decoded.
      const info = probe ?? await api.viewerVideoProbe(file.id);
      if (!Number.isFinite(info.duration_sec) || info.duration_sec > 7 * 86400) {
        throw new Error(t("This video can’t be edited here.", "暂不支持剪辑这段视频。"));
      }
      if (info.duration_sec < CLIP_MIN || Math.round(info.duration_sec * editFrameRate(info.fps)) < 1) {
        throw new Error(t("This video is too short to edit.", "视频太短，无法剪辑。"));
      }
      setProbe(info);
      if (!thumbnails.length) {
        void api.viewerVideoThumbnails(file.id, 12).then(setThumbnails).catch(() => {});
      }
    } catch (error) {
      setTrimming(false);
      setActionError(errorMessage(error));
    } finally {
      setLoadingTrimAssets(false);
    }
  }, [file.id, probe, thumbnails]);

  useEffect(() => {
    registerCloseGuard({
      busy: busy || sendingMedia || forwardOpen || exportRunning,
      needsConfirm: () => exportRunning || pendingVideoEdit || hasUnsentEdits,
      promptClose: () => {
        if (exportRunning) {
          setPendingDiscardAction(() => () => {
            forceCloseWindow();
          });
          return;
        }
        setPendingDiscardAction(() => () => {
          setTrimPlan(null);
          setTrimming(false);
          setForwardOpen(false);
          forceCloseWindow();
        });
      },
    });
    return () => registerCloseGuard(undefined);
  }, [busy, sendingMedia, forwardOpen, exportRunning, forceCloseWindow, hasUnsentEdits, pendingVideoEdit, registerCloseGuard]);

  // Seamlessly switch playback to the verified local original once downloaded.
  useEffect(() => {
    if (!prevHasOriginal.current && hasOriginal) {
      const el = videoRef.current;
      if (el) {
        resumeState.current = { time: el.currentTime || 0, play: !el.paused };
      }
      setFailed(false);
      setLoaded(false);
      setSourceRevision(value => value + 1);
      setNotice(t("Playing original", "正在播放原视频"));
      if (pendingOpenTrimmer) {
        void openTrimmer();
      }
    }
    prevHasOriginal.current = hasOriginal;
  }, [hasOriginal, openTrimmer, pendingOpenTrimmer]);

  useEffect(() => {
    if (!origDownloading) return;
    const timer = globalThis.setInterval(() => {
      void refresh();
    }, 250);
    return () => globalThis.clearInterval(timer);
  }, [origDownloading, refresh]);

  async function operate(action: () => Promise<void>) {
    setActionError("");
    setNotice("");
    try { await action(); }
    catch (error) { setActionError(errorMessage(error)); }
  }
  async function performStep(forward: boolean) {
    if (busy || !(forward ? next : previous)) return;
    setBusy(true);
    await operate(async () => {
      await invoke("image_viewer_step", { id: file.id, forward });
      await refresh();
    });
    setBusy(false);
  }
  function step(forward: boolean) {
    if (busy || sendingMedia || !(forward ? next : previous) || exportRunning) return;
    if (pendingVideoEdit || hasUnsentEdits) {
      setPendingDiscardAction(() => () => {
        setTrimPlan(null);
        setTrimming(false);
        void performStep(forward);
      });
      return;
    }
    void performStep(forward);
  }
  async function save() {
    if (busy) return;
    setBusy(true);
    await operate(async () => {
      const transfer = await api.save(file.id);
      if (transfer) {
        setRequestedSave(true);
        await refresh();
      }
    });
    setBusy(false);
  }
  async function downloadOriginal() {
    if (origDownloading) return;
    setStartingOriginal(true);
    setActionError("");
    try {
      await api.viewerDownloadOriginalVideo(file.id);
      await refresh();
    } catch (error) {
      setActionError(errorMessage(error));
    } finally {
      setStartingOriginal(false);
    }
  }
  async function cancelOriginalDownload() {
    setPendingOpenTrimmer(false);
    setActionError("");
    try {
      await api.viewerCancelOriginalVideo(file.id);
      await refresh();
    } catch (error) {
      setActionError(errorMessage(error));
    }
  }
  function clickEditTrim() {
    if (draft || exportRunning || sendingMedia || (failed && hasOriginal && !trimming)) return;
    if (trimming) {
      if (pendingVideoEdit) setPendingDiscardAction(() => () => setTrimming(false));
      else setTrimming(false);
      return;
    }
    if (hasOriginal) {
      void openTrimmer();
      return;
    }
    if (origDownloading) {
      setPendingOpenTrimmer(true);
      setNotice(t("Will open trimmer once original video finishes downloading", "原视频下载完成后将自动进入剪辑"));
      return;
    }
    setConfirmOriginalDownload(true);
  }
  async function handleCancelExport() {
    setConfirmingCancelExport(false);
    await operate(async () => {
      await exporter.cancel();
      setNotice(t("Export cancelled", "已取消导出"));
    });
  }

  async function saveEdited(plan: VideoEditPlan, format: "mp4" | AudioExportFormat) {
    if (busyExport.current) return;
    busyExport.current = true;
    try {
      await operate(async () => {
        const saved = await exporter.render(plan, format, id => api.viewerSaveVideoExport(file.id, id));
        if (saved) setNotice(format === "mp4" ? t("Video saved", "视频已保存") : t("Audio saved", "音频已保存"));
      });
    } finally { busyExport.current = false; }
  }

  async function executeSendVideo(batchId: string, targets: ForwardTarget[]): Promise<ResolvedForwardAttempt> {
    if (!trimPlan) return { batchId, items: await api.viewerSendUnedited(file.id, batchId, targets) };
    setActionError("");
    setNotice("");
    setForwardOpen(false);
    try {
      const items = await exporter.render(trimPlan, "mp4", id => api.viewerSendTrimmedVideo(
        file.id, id, batchId, targets, editedFileName(file.name, "video", "mp4"),
      ));
      if (!items) return { batchId, items: [] };
      const failed = items.find(item => item.status === "failed");
      if (failed) throw new Error(failed.error || t("Could not send media", "发送失败"));
      forceCloseWindow();
      return { batchId, items };
    } catch (error) {
      setActionError(errorMessage(error));
      throw error;
    }
  }

  async function sendCurrentChat() {
    if (sendingMedia || exportRunning || trimming || failed || draft) return;
    const sendKey = file.id + ":" + JSON.stringify(trimPlan);
    if (!pendingCurrentSendRef.current || pendingCurrentSendRef.current.key !== sendKey) {
      pendingCurrentSendRef.current = {
        key: sendKey,
        batchId: crypto.randomUUID(),
        target: { conversation_id, attachment_id: crypto.randomUUID() },
      };
    }
    const { batchId, target } = pendingCurrentSendRef.current;
    if (trimPlan) {
      setSendingMedia(true);
      try { await executeSendVideo(batchId, [target]); }
      catch { /* executeSendVideo reports the failure in the viewer. */ }
      finally { setSendingMedia(false); }
      return;
    }
    setActionError("");
    setNotice("");
    setSendingMedia(true);
    try {
      const res = await api.viewerSendUnedited(file.id, batchId, [target]);
      const failedItem = res.find(item => item.status === "failed");
      if (failedItem) {
        throw new Error(failedItem.error || t("Could not send media", "发送失败"));
      }
      pendingCurrentSendRef.current = null;
      forceCloseWindow();
    } catch (error) {
      setActionError(errorMessage(error));
    } finally {
      setSendingMedia(false);
    }
  }

  const saving = requestedSave && (download?.status === "running" || download?.status === "queued");
  const saveError = requestedSave && download && ["expired", "failed", "paused"].includes(download.status)
    ? (download.error ? errorMessage(download.error) : t("The video could not be saved. Try again.", "无法保存视频，请重试。")) : "";
  const saveStatus = saving ? t("Saving video…", "正在保存视频…") : requestedSave && download?.status === "complete" ? t("Video saved", "视频已保存") : "";
  const origPct = origDownload && origDownload.total > 0
    ? Math.min(100, Math.round((origDownload.received / origDownload.total) * 100)) + "%"
    : "";
  const videoSrc = hasOriginal
    ? api.mediaUrl(file.id, "video-original") + (sourceRevision ? "&rev=" + sourceRevision : "")
    : api.mediaUrl(file.id, "video-stream") + (sourceRevision ? "&rev=" + sourceRevision : "");

  return <div className="image-canvas" data-editing-video={trimming || undefined} onKeyDown={event => {
    if (forwardOpen || event.defaultPrevented || event.nativeEvent.isComposing
      || document.querySelector("dialog[open], [role=menu]")) return;
    if (outputPlan && (event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "m"
      && !event.shiftKey && !event.altKey) {
      event.preventDefault();
      if (!event.repeat && !draft && !exportRunning && !busy && !sendingMedia) void saveEdited(outputPlan, "mp4");
      return;
    }
    if (trimming || handlesOwnKeys(event)) return;
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "s" && !event.shiftKey) {
      event.preventDefault();
      if (!draft && !saving && !sendingMedia && !exportRunning) {
        if (trimPlan) void saveEdited(trimPlan, "mp4");
        else void save();
      }
    } else if (event.target instanceof HTMLVideoElement) {
      return;
    } else if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
      event.preventDefault();
      step(event.key === "ArrowRight");
    }
  }}>
    <ViewerToolbar fullscreen={fullscreen}>
      <div>
        {tool(t("Previous media", "上一项"), <ChevronLeft size={18} />, () => step(false), busy || sendingMedia || !previous || exportRunning)}
        {tool(t("Next media", "下一项"), <ChevronRight size={18} />, () => step(true), busy || sendingMedia || !next || exportRunning)}
      </div>
      <div>
        {!draft && tool(t("Trim video", "剪辑视频"), <Scissors size={18} />, clickEditTrim, busy || (failed && hasOriginal && !trimming) || exportRunning || sendingMedia, trimming || hasUnsentEdits)}
        {!draft && tool(trimming || trimPlan ? t("Export MP4", "导出 MP4") : t("Save video", "保存视频"),
          <Download size={18} />, () => { if (outputPlan) void saveEdited(outputPlan, "mp4"); else void save(); },
          busy || saving || sendingMedia || exportRunning || (trimming && !workingPlan), undefined,
          trimming || trimPlan ? "Control+M" : "Control+S")}
        {tool(fullscreen ? t("Exit full screen", "退出全屏") : t("Full screen", "全屏"), fullscreen ? <Minimize size={18} /> : <Maximize size={18} />,
          () => void operate(() => changeFullscreen(!fullscreen)))}
      </div>
      {!draft && (
        <div>
          <ViewerSplitSendButton
            disabled={failed || trimming || exportRunning || busy}
            busy={sendingMedia}
            onSendCurrent={() => void sendCurrentChat()}
            onOpenForward={() => setForwardOpen(true)}
          />
        </div>
      )}
    </ViewerToolbar>
    <div className="video-workspace">
    <div className="video-layout" data-trimming={trimming || undefined}
      style={{ "--trim-preview": `${previewHeight}%` } as CSSProperties}>
    <div ref={stage} className="image-stage video-stage" tabIndex={0} aria-label={file.name}>
      {!failed && <video
        ref={videoRef}
        key={sourceRevision}
        className="video-stage-player"
        src={videoSrc}
        poster={api.mediaUrl(file.id, "video-cover")}
        controls={loaded && !trimming && !trimPlan}
        controlsList="nodownload noremoteplayback"
        playsInline
        preload="auto"
        disablePictureInPicture
        aria-label={file.name}
        onLoadedMetadata={event => {
          const el = event.currentTarget;
          if (resumeState.current) {
            const { time, play } = resumeState.current;
            resumeState.current = null;
            if (time > 0 && Number.isFinite(el.duration) && time < el.duration) {
              el.currentTime = time;
            }
            if (play && !trimming && !trimPlan) void el.play().catch(() => {});
          }
        }}
        onLoadedData={() => setLoaded(true)}
        onError={() => { setLoaded(false); setFailed(true); }}
      />}
      {!trimming && loaded && trimPlan && <VideoSequencePreview plan={trimPlan} videoRef={videoRef} />}
      {exporter.progress && <VideoExportBar
        progress={exporter.progress}
        format={exporter.format}
        confirmingCancel={confirmingCancelExport}
        onRequestCancel={() => setConfirmingCancelExport(true)}
        onConfirmCancel={() => void handleCancelExport()}
        onContinueExport={() => setConfirmingCancelExport(false)}
      />}
      {!loaded && !(trimming && loadingTrimAssets) && <div className="image-viewer-note">
        {failed ? <>
          <p role="alert">{hasOriginal || draft ? t("Couldn’t play this video.", "暂时无法播放此视频。")
            : t("Preview unavailable. You can still download the original.", "预览不可用，可以查看原视频。")}</p>
          <div className="video-error-actions">
            <button type="button" className="button subtle small" onClick={() => {
              setFailed(false);
              setSourceRevision(value => value + 1);
            }}><RotateCcw size={16} /> {t("Retry", "重试")}</button>
          </div>
        </> : <PreviewWait since={sourceRevision ? undefined : previewStart} overlay label={t("Loading video", "正在加载视频")} />}
      </div>}
      {trimming && loadingTrimAssets && (
        <div className="image-viewer-note">
          <PreviewWait overlay label={t("Loading timeline", "正在加载时间线")} />
        </div>
      )}
      {!draft && !hasOriginal && !trimming && <div className="viewer-original-video-bar">
        {origDownloading ? <>
          <span className="viewer-original-video-pill" role="status">
            <LoaderCircle className="preview-spinner" size={14} aria-hidden />
            {origDownload?.status === "verifying"
              ? t("Checking video…", "正在检查原视频…")
              : `${t("Downloading original", "正在下载原视频")} ${origPct}`}
          </span>
          <button type="button" className="viewer-original-video-cancel" aria-label={t("Cancel original download", "取消原视频下载")}
            onClick={() => void cancelOriginalDownload()}><X size={14} /></button>
        </> : <button type="button" className="viewer-original-video-btn" onClick={() => void downloadOriginal()}>
          {origDownload?.status === "failed"
            ? `${t("Retry original", "重试原视频")} ${decimalSize(video?.original_size ?? file.size)}`
            : `${t("View original video", "查看原视频")} ${decimalSize(video?.original_size ?? file.size)}`}
        </button>}
      </div>}
      <ViewerStatus error={actionError || saveError || (origDownload?.error && errorMessage(origDownload.error))}
        status={notice || saveStatus} saving={saving} />
    </div>
    {trimming && <div className="video-trim-divider" role="separator" tabIndex={0}
      aria-label={t("Resize video preview", "调整视频预览高度")} aria-orientation="horizontal"
      aria-valuemin={25} aria-valuemax={75} aria-valuenow={previewHeight}
      onKeyDown={event => {
        const step = event.key === "ArrowUp" ? -5 : event.key === "ArrowDown" ? 5 : 0;
        if (!step) return;
        event.preventDefault();
        setPreviewHeight(value => Math.max(25, Math.min(75, value + step)));
      }}
      onPointerDown={event => {
        if (event.button === 0) event.currentTarget.setPointerCapture(event.pointerId);
      }}
      onPointerMove={event => {
        if (!event.currentTarget.hasPointerCapture(event.pointerId)) return;
        const bounds = event.currentTarget.parentElement?.getBoundingClientRect();
        if (bounds?.height) setPreviewHeight(Math.round(Math.max(25, Math.min(75,
          (event.clientY - bounds.top) * 100 / bounds.height))));
      }} />}
      {trimming && !loadingTrimAssets && probe && (
        <div className="video-trim-pane">
        <VideoTrimmer
          attachmentId={file.id}
          videoRef={videoRef}
          initialPlan={trimPlan}
          onPlanChange={setWorkingPlan}
          probe={probe}
          hasAudio={probe.has_audio}
          thumbnails={thumbnails}
          peaks={peaks}
          onExportAudio={saveEdited}
          onComplete={plan => {
            setTrimPlan(plan);
            setTrimming(false);
            setPendingVideoEdit(false);
          }}
          onRequestCancel={dirty => {
            if (!dirty) {
              setTrimming(false);
              return;
            }
            setPendingDiscardAction(() => () => setTrimming(false));
          }}
          onPendingEditChange={setPendingVideoEdit}
        />
        </div>
      )}
    </div>
    </div>
    <MediaForwardPicker
      open={forwardOpen}
      submitting={sendingMedia}
      onClose={() => setForwardOpen(false)}
      onConfirm={async (batchId, targets) => {
        if (trimPlan) {
          setSendingMedia(true);
          try { return await executeSendVideo(batchId, targets); }
          finally { setSendingMedia(false); }
        }
        setSendingMedia(true);
        try {
          const res = await executeSendVideo(batchId, targets);
          if (!res.items.some(item => item.status === "failed")) {
            forceCloseWindow();
          }
          return res;
        } finally {
          setSendingMedia(false);
        }
      }}
      onRetryFailed={async (batchId, fullTargets) => {
        setSendingMedia(true);
        try {
          return await executeSendVideo(batchId, fullTargets);
        } finally {
          setSendingMedia(false);
        }
      }}
      onDoneAfterPartial={() => forceCloseWindow()}
    />
    {confirmOriginalDownload && (
      <Dialog title={t("Download original video?", "下载原视频以剪辑？")} close={() => setConfirmOriginalDownload(false)}>
        <p className="viewer-dialog-copy">
          {t(
            `Download the original (${decimalSize(video?.original_size ?? file.size)}) to start trimming.`,
            `剪辑需要原视频，大小为 ${decimalSize(video?.original_size ?? file.size)}。`,
          )}
        </p>
        <div className="viewer-dialog-actions">
          <button type="button" className="button subtle" onClick={() => setConfirmOriginalDownload(false)}>
            {t("Cancel", "取消")}
          </button>
          <button type="button" className="button primary" onClick={() => {
            setConfirmOriginalDownload(false);
            setPendingOpenTrimmer(true);
            void downloadOriginal();
          }}>
            {t("Download now", "立即下载")}
          </button>
        </div>
      </Dialog>
    )}
    {pendingDiscardAction && <DiscardEdits kind="video" exporting={exportRunning}
      keep={() => setPendingDiscardAction(null)}
      discard={() => { setPendingDiscardAction(null); pendingDiscardAction(); }} />}
  </div>;
}
