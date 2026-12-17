import { useEffect, useEffectEvent, useLayoutEffect, useRef, useState } from "react";
import type { ReactNode } from "react";
import { flushSync } from "react-dom";
import { errorMessage } from "./api";
import { Dialog } from "./common";
import { DesktopMenus } from "./context-menu";
import type { MenuItem } from "./context-menu";
import { decimalSize } from "./file-labels";
import { Check, LoaderCircle, Minus, Pause, Play, Plus, Redo2, Scissors, Trash2, Undo2, X } from "./icons";
import { t } from "./locale";
import { MediaSplitButton } from "./media-split-button";
import type { AudioExportFormat, VideoExportBarProps, VideoTrimmerProps } from "./media-viewer-types";
import {
  clipEnd, clipLimits, commitTrimHistory, createTrimHistory, cutRate, editFrameRate, entireSource, focusClip, formatTrimTime,
  moveClip, parseTrimTime, redoTrimHistory, removeClip, sameClips, samePlan, snapTime, sourceEnd, splitAt,
  stepFrame, trimClip, undoTrimHistory,
} from "./video-trimmer";
import type { Sequence, TrimEdge } from "./video-trimmer";
import { SpeakerIcon, useSequenceMonitor } from "./video-trimmer-monitor";
import { TrimTimeline } from "./video-trimmer-timeline";

export { VideoSequencePreview } from "./video-trimmer-monitor";

const paths = {
  link: "M9.4 7.6 12 5a5 5 0 1 1 7 7l-2.6 2.6M7.6 9.4 5 12a5 5 0 1 0 7 7l2.6-2.6M8.9 15.1l6.2-6.2",
  unlink: "m12.7 4.3.5-.5a5 5 0 1 1 7 7l-2 2M11.3 19.7l-.5.5a5 5 0 1 1-7-7l2-2M3 3l18 18",
  export: "M3 10v4M6.5 7v10M10 3v18M13.5 7v10M17 10v4M20.5 8v-6m-3 3 3-3 3 3",
  fit: "M8 5H4v14h4m8-14h4v14h-4M8 12h8m-5-3-3 3 3 3m2-6 3 3-3 3",
  duration: "M3 8V4h4m10 0h4v4M3 16v4h4m10 0h4v-4M7 12h10",
};

function CutIcon({ name }: { name: keyof typeof paths }) {
  return <svg width="17" height="17" viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor"
    strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round"><path d={paths[name]} /></svg>;
}

function TransportIcon({ kind, right }: { kind: "step" | "mark"; right?: boolean }) {
  return <svg width="19" height="19" viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor"
    strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round">
    <g transform={right ? "translate(24 0) scale(-1 1)" : undefined}>
      {kind === "step"
        ? <path d="M5 5v14M18.5 5.7q0-1.2-1.1-.5l-8.8 6q-1 .8 0 1.6l8.8 6q1.1.7 1.1-.5Z" />
        : <path d="M10 3.5H6q-1.7 0-1.7 1.7v13.6q0 1.7 1.7 1.7H10m0-8.5h10m-6-4-4 4 4 4" />}
    </g>
  </svg>;
}

function Tool({ label, shortcut, disabled, pressed, onClick, children, className = "" }: {
  label: string;
  shortcut?: string;
  disabled?: boolean;
  pressed?: boolean;
  onClick: () => void;
  children: ReactNode;
  className?: string;
}) {
  return <button type="button" className={"icon-button video-trimmer-icon-btn " + className}
    aria-label={label} title={shortcut ? label + " (" + shortcut.replace("Control+", "Ctrl+") + ")" : label}
    aria-pressed={pressed} aria-keyshortcuts={shortcut} disabled={disabled} onClick={onClick}>{children}</button>;
}

function TimeField({ edge, state, duration, fps, position = 0, onPause, onCommit }: {
  edge: TrimEdge | "playhead";
  position?: number;
  state: Sequence;
  duration: number;
  fps: number;
  onPause: () => void;
  onCommit: (sec: number) => void;
}) {
  const clip = focusClip(state);
  const playhead = edge === "playhead";
  const value = playhead ? position : edge === "start" ? clip.source : sourceEnd(clip);
  const caption = playhead ? t("Go to time", "跳转到时间") : edge === "start" ? t("In", "入点") : t("Out", "出点");
  const [draft, setDraft] = useState<string | null>(null);
  const { low, high } = playhead ? { low: 0, high: duration } : clipLimits(state, edge, duration, fps);
  const sec = draft === null ? null : parseTrimTime(draft);
  const valid = sec !== null && sec >= low - .0005 && sec <= high + .0005;
  const invalid = draft !== null && !valid;
  const limits = formatTrimTime(low) + " – " + formatTrimTime(high);

  return <label className="video-trimmer-time-item" title={limits}>
    {!playhead && <span className="video-trimmer-time-label">{caption}</span>}
    <input className="trim-time-input" value={draft ?? formatTrimTime(value)} aria-label={caption}
      autoComplete="off" spellCheck={false} inputMode="decimal" maxLength={16}
      aria-invalid={invalid || undefined}
      onFocus={event => { onPause(); event.currentTarget.select(); }}
      onChange={event => setDraft(event.target.value)}
      onBlur={() => {
        if (valid) onCommit(sec);
        setDraft(null);
      }}
      onKeyDown={event => {
        if (draft === null && (event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "m") return;
        event.stopPropagation();
        if (event.nativeEvent.isComposing) return;
        if (event.key === "Escape") {
          event.preventDefault();
          setDraft(null);
          event.currentTarget.select();
        } else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
          event.preventDefault();
          let next = valid ? sec : value;
          for (let n = 0; n < (event.shiftKey ? 10 : 1); n++) {
            next = stepFrame(next, cutRate(state, fps), event.key === "ArrowUp" ? 1 : -1, low, high);
          }
          setDraft(formatTrimTime(next));
        } else if (event.key === "Enter") {
          event.preventDefault();
          if (invalid) event.currentTarget.select();
          else {
            const root = event.currentTarget.closest(".video-trimmer");
            event.currentTarget.blur();
            root?.querySelector<HTMLElement>('[data-trim-handle="' + edge + '"]')?.focus({ preventScroll: true });
          }
        }
      }} />
    {invalid && <span className="trim-time-limits" role="status">{limits}</span>}
  </label>;
}

export function VideoTrimmer(props: VideoTrimmerProps) {
  return <TrimSession key={props.attachmentId} {...props} />;
}

function TrimSession({
  videoRef, initialPlan, probe, hasAudio, thumbnails, peaks, onExportAudio, onPlanChange, onComplete, onRequestCancel, onPendingEditChange,
}: VideoTrimmerProps) {
  const { duration_sec: duration } = probe;
  const fps = editFrameRate(probe.fps);
  const panel = useRef<HTMLElement>(null);
  const lastFocus = useRef<HTMLElement | null>(null);
  const [source] = useState(() => entireSource(duration, hasAudio));
  const [baseline] = useState(() => initialPlan ?? source);
  const [history, setHistory] = useState(() => createTrimHistory(baseline, hasAudio));
  const [live, setLive] = useState<Sequence | null>(null);
  const [zoom, setZoom] = useState(1);
  const [relink, setRelink] = useState(false);
  const [exporting, setExporting] = useState(false);
  const state = live ?? history.present;
  const { plan, selected } = state;
  const active = focusClip(state);
  const dirty = !samePlan(baseline, plan);
  const { position, start, end, playing, failed, seek, pause, toggle, originalMute, quiet, toggleQuiet } =
    useSequenceMonitor({ plan, videoRef });
  const hasSound = !!plan.audio.length;
  const splitTime = snapTime(position, cutRate(state, fps), duration);
  const linkLabel = plan.linked ? t("Unlink", "取消链接") : t("Link", "链接");
  const muteLabel = plan.muted ? t("Unmute track", "取消静音") : t("Mute track", "音轨静音");
  const splitLabel = t("Split at playhead", "在播放头处分割");
  const deleteLabel = t("Delete clip", "删除片段");
  const playbackLabel = playing ? t("Pause", "暂停") : t("Play", "播放");
  const audioLabel = t("Export audio", "导出音轨");
  const maxZoom = Math.min(32, Math.max(1, 2 ** Math.ceil(Math.log2(duration * (fps || 30) / 16))));

  // Deleting the focused segment (or disabling the last active tool) would
  // otherwise move focus to the document and strand keyboard users outside.
  useLayoutEffect(() => {
    if (live || !panel.current || !lastFocus.current) return;
    const previous = lastFocus.current;
    const lost = document.activeElement === document.body &&
      (!previous.isConnected || previous.matches(":disabled"));
    const follow = document.activeElement === previous && previous.hasAttribute("data-trim-clip");
    if (!lost && !follow) return;
    panel.current.querySelector<HTMLElement>('[data-trim-clip="' + selected.track + '"][data-index="' + selected.index + '"]')
      ?.focus({ preventScroll: true });
  }, [history, live, zoom, exporting, selected]);

  useEffect(() => { onPlanChange?.(history.present.plan); }, [history.present.plan, onPlanChange]);
  useEffect(() => { onPendingEditChange(dirty); }, [dirty, onPendingEditChange]);
  useEffect(() => () => onPendingEditChange(false), [onPendingEditChange]);

  function commit(next: Sequence) {
    pause();
    setLive(null);
    setHistory(previous => commitTrimHistory(previous, next));
  }

  function changeHistory(redo: boolean) {
    pause();
    setLive(null);
    setHistory(redo ? redoTrimHistory : undoTrimHistory);
  }

  function trim(edge: TrimEdge, time: number) {
    const next = trimClip(state, edge, time, duration, fps);
    commit(next);
    const clip = focusClip(next);
    seek(edge === "start" ? clip.at : clipEnd(clip));
  }

  function mark(edge: TrimEdge) {
    trim(edge, active.source + position - active.at);
  }

  function split(next = state, time = splitTime) {
    const result = splitAt(next, time, fps);
    if (result === next) return;
    commit(result);
    seek(time);
  }

  function remove(next = state) {
    const result = removeClip(next);
    if (result === next) return;
    commit(result);
    seek(Math.min(duration, focusClip(next).at));
  }

  function move(amount: number) {
    const next = moveClip(state, active.at + amount, duration);
    commit(next);
    seek(focusClip(next).at);
  }

  function link(next = state) {
    if (!hasAudio) return;
    if (!plan.linked && !sameClips(plan.video, plan.audio)) {
      pause();
      setRelink(true);
      return;
    }
    commit({ ...next, plan: { ...plan, linked: !plan.linked } });
  }

  function mute(next = state) {
    if (hasSound) commit({ ...next, plan: { ...plan, muted: !plan.muted } });
  }

  async function exportAudio(format: AudioExportFormat) {
    if (exporting || !hasSound) return;
    pause();
    setExporting(true);
    try {
      await onExportAudio(plan, format);
    } finally {
      setExporting(false);
    }
  }

  function menu(next: Sequence, time: number): MenuItem[] {
    commit(next);
    seek(time);
    const items: MenuItem[] = [];
    if (hasAudio) items.push({
      label: linkLabel, icon: <CutIcon name={plan.linked ? "unlink" : "link"} />, action: () => link(next),
    });
    const clip = focusClip(next);
    items.push({
      label: splitLabel, icon: <Scissors size={16} />,
      disabled: time <= clip.at || time >= clipEnd(clip) || splitAt(next, time, fps) === next,
      action: () => split(next, time),
    });
    if (next.selected.track === "audio") {
      items.push({ label: muteLabel, icon: <SpeakerIcon muted={!plan.muted} />, action: () => mute(next) });
    }
    items.push({
      label: deleteLabel, icon: <Trash2 size={16} />, disabled: removeClip(next) === next,
      divider: true, danger: true, action: () => remove(next),
    });
    return items;
  }

  function changeZoom(direction: -1 | 1) {
    const next = Math.max(1, Math.min(maxZoom, zoom * (direction > 0 ? 2 : .5)));
    if (next === zoom) return false;
    setZoom(next);
    return true;
  }

  function step(dir: -1 | 1) {
    seek(stepFrame(position, fps, dir, 0, duration));
  }

  const shortcut = useEffectEvent((event: KeyboardEvent) => {
    const el = event.target;
    if (event.defaultPrevented || event.isComposing || event.altKey || !(el instanceof Element)
      || !el.closest(".video-trimmer, .video-stage") || el.closest("input, dialog, .media-split-options") || live) return;
    const key = event.key.toLowerCase();
    if (el.closest("[data-fade-handle]") && !event.ctrlKey && !event.metaKey &&
        (key.startsWith("arrow") || ["home", "end", "backspace", "delete", "enter"].includes(key))) return;
    const dir = key === "arrowright" || key === "arrowup" ? 1 : -1;
    const edge = el.closest<HTMLElement>("[data-trim-handle]")?.dataset.trimHandle;
    if (event.ctrlKey || event.metaKey) {
      if (key === "z" || key === "y") changeHistory(key === "y" || event.shiftKey);
      else if (key === "k") split();
      else if (key === "l" && hasAudio) link();
      else return;
    } else if (key === " " && !el.closest("button:not([data-trim-clip])")) {
      if (!event.repeat) toggle();
    } else if (key === "i" || key === "o") mark(key === "i" ? "start" : "end");
    else if (key === "s") split();
    else if (key === "m" && hasSound) mute();
    else if (key === "delete" || key === "backspace") remove();
    else if (key === "-" || key === "_") changeZoom(-1);
    else if (key === "+" || key === "=") changeZoom(1);
    else if (key === "0") setZoom(1);
    else if (["arrowright", "arrowleft", "arrowup", "arrowdown", "home", "end"].includes(key)) {
      if (el.closest(".media-split-button")) return;
      const endpoint = key === "home" || key === "end";
      const next = (value: number, low: number, high: number) => {
        if (endpoint) return key === "home" ? low : high;
        const rate = edge ? cutRate(state, fps) : fps;
        for (let i = 0; i < (event.shiftKey ? 10 : 1); i++) value = stepFrame(value, rate, dir, low, high);
        return value;
      };
      if (edge === "start" || edge === "end") {
        const { low, high } = clipLimits(state, edge, duration, fps);
        trim(edge, next(edge === "start" ? active.source : sourceEnd(active), low, high));
      } else if (event.shiftKey && el.closest("[data-trim-clip]")) {
        move(next(active.at, 0, duration) - active.at);
      } else seek(next(position, 0, duration));
    } else return;
    event.preventDefault();
    event.stopPropagation();
  });

  useEffect(() => {
    const root = videoRef.current?.closest<HTMLElement>(".video-layout");
    const handle = (event: KeyboardEvent) => shortcut(event);
    root?.addEventListener("keydown", handle);
    return () => root?.removeEventListener("keydown", handle);
  }, [videoRef]);

  return <section ref={panel} onFocusCapture={event => { lastFocus.current = event.target; }}
    onPointerDownCapture={event => {
      // Commit any pending timecode before a drag snapshots the current plan.
      // Otherwise even a click on a different clip could restore the old edit.
      const input = document.activeElement;
      if (!(input instanceof HTMLInputElement) || !event.currentTarget.contains(input) || input === event.target) return;
      if (input.closest(".trim-fade-panel")?.contains(event.target as Node)) return;
      flushSync(() => input.blur());
    }}
    className="video-trimmer" aria-label={t("Video editor", "视频剪辑")}
    data-long={duration >= 3600 || undefined} data-audio={hasAudio || undefined}>
    {originalMute && hasSound && !plan.muted && <Tool className="trim-monitor-volume"
      label={quiet ? t("Unmute preview", "取消预览静音") : t("Mute preview", "预览静音")}
      pressed={quiet} onClick={toggleQuiet}><SpeakerIcon muted={quiet} /></Tool>}
    <div className="trim-transport">
      <div className="trim-readout">
        <TimeField edge="playhead" state={state} duration={duration} fps={fps} position={position}
          onPause={pause} onCommit={time => seek(snapTime(time, cutRate(state, fps), duration))} />
        <span>{probe.width} × {probe.height} · {Number(fps.toFixed(2))} fps</span>
      </div>
      <div className="trim-tools trim-playback">
        <Tool label={t("Mark in", "标记入点")} shortcut="I" onClick={() => mark("start")}><TransportIcon kind="mark" /></Tool>
        <Tool label={t("Previous frame", "上一帧")} shortcut="ArrowLeft" onClick={() => step(-1)}><TransportIcon kind="step" /></Tool>
        <Tool label={playbackLabel} shortcut="Space" onClick={toggle} className="video-trimmer-play">
          {playing ? <Pause size={18} /> : <Play size={18} />}
        </Tool>
        <Tool label={t("Next frame", "下一帧")} shortcut="ArrowRight" onClick={() => step(1)}><TransportIcon kind="step" right /></Tool>
        <Tool label={t("Mark out", "标记出点")} shortcut="O" onClick={() => mark("end")}><TransportIcon kind="mark" right /></Tool>
      </div>
      <div className="trim-tools video-trimmer-actions">
        <div className="trim-tools trim-history">
          <Tool label={t("Undo", "撤销")} shortcut="Control+Z" disabled={!history.past.length}
            onClick={() => changeHistory(false)}><Undo2 size={16} /></Tool>
          <Tool label={t("Redo", "重做")} shortcut="Control+Y" disabled={!history.future.length}
            onClick={() => changeHistory(true)}><Redo2 size={16} /></Tool>
        </div>
        <Tool label={t("Cancel", "取消")} onClick={() => { pause(); onRequestCancel(dirty); }}><X size={17} /></Tool>
        <Tool label={t("Done", "完成")} className="primary" onClick={() => {
          pause();
          onComplete(samePlan(source, plan) ? null : plan);
        }}><Check size={17} /></Tool>
      </div>
    </div>

    <div className="trim-editbar">
      <div className="trim-tools trim-commands">
        {hasAudio && <Tool label={linkLabel} shortcut="Control+L" pressed={plan.linked} onClick={() => link()}>
          <CutIcon name={plan.linked ? "link" : "unlink"} />
        </Tool>}
        <Tool label={splitLabel} shortcut="Control+K" disabled={splitAt(state, splitTime, fps) === state}
          onClick={() => split()}><Scissors size={17} /></Tool>
        <Tool label={deleteLabel} shortcut="Delete" disabled={removeClip(state) === state}
          onClick={() => remove()}><Trash2 size={16} /></Tool>
        {hasAudio && <MediaSplitButton className="trim-audio-export"
          label={audioLabel + " · M4A"} menuLabel={t("Audio format", "音频格式")}
          disabled={exporting || !hasSound} run={() => void exportAudio("m4a")}
          choices={["m4a", "mp3", "wav"].map(format => ({
            label: format.toUpperCase(), run: () => void exportAudio(format as AudioExportFormat),
          }))}><CutIcon name="export" /><span>{audioLabel}</span></MediaSplitButton>}
      </div>
      <div className="trim-time-fields">
        {(["start", "end"] as const).map(edge => <TimeField key={edge} edge={edge} state={state}
          duration={duration} fps={fps} onPause={pause} onCommit={value => trim(edge, value)} />)}
        <time className="trim-length" title={t("Sequence duration", "成片时长")}>
          <CutIcon name="duration" />{formatTrimTime(end - start)}
        </time>
      </div>
      <div className="trim-tools trim-zoom">
        <Tool label={t("Zoom out", "缩小时间线")} shortcut="-" disabled={zoom <= 1}
          onClick={() => changeZoom(-1)}><Minus size={15} /></Tool>
        <Tool label={t("Fit timeline", "适合窗口")} shortcut="0" disabled={zoom <= 1}
          onClick={() => setZoom(1)}><CutIcon name="fit" /></Tool>
        <Tool label={t("Zoom in", "放大时间线")} shortcut="+" disabled={zoom >= maxZoom}
          onClick={() => changeZoom(1)}><Plus size={15} /></Tool>
      </div>
    </div>

    <div className="trim-sequence">
      <div className="trim-track-headers">
        <div className="trim-v1" title={t("Video", "视频")}>V1</div>
        {hasAudio && <div className="trim-a1">
          <span title={t("Audio", "音频")}>A1</span>
          <Tool label={muteLabel} pressed={plan.muted} shortcut="M" disabled={!hasSound}
            onClick={() => mute()}><SpeakerIcon muted={plan.muted} /></Tool>
        </div>}
      </div>
      <DesktopMenus>
        <TrimTimeline state={state} duration={duration} position={position} fps={fps} zoom={zoom} onZoom={changeZoom}
          frames={thumbnails} peaks={peaks} hasAudio={hasAudio} onFinish={commit} onMenu={menu}
          onPreview={(next, sec) => { setLive(next); seek(sec); }} />
      </DesktopMenus>
    </div>
    {failed && <div className="trim-failure" role="alert">{t("Couldn’t play preview", "无法播放预览")}</div>}
    {relink && <Dialog title={t("Link audio to video?", "将音轨与画面重新链接？")} close={() => setRelink(false)}>
      <p className="viewer-dialog-copy">{t("This replaces your audio edits with sound from the video clips.",
        "音轨将改用各视频片段的原声，替换当前音轨剪辑。")}</p>
      <div className="viewer-dialog-actions">
        <button type="button" className="button subtle" onClick={() => setRelink(false)}>{t("Cancel", "取消")}</button>
        <button type="button" className="button primary" onClick={() => {
          setRelink(false);
          commit({ ...state, plan: { ...plan, audio: plan.video, linked: true }, selected: { track: "video", index: 0 } });
        }}>{t("Link", "链接")}</button>
      </div>
    </Dialog>}
  </section>;
}

export function VideoExportBar({
  progress,
  format,
  confirmingCancel,
  onRequestCancel,
  onConfirmCancel,
  onContinueExport,
}: VideoExportBarProps) {
  const clamped = Math.max(0, Math.min(1, Number.isFinite(progress.progress) ? progress.progress : 0));
  const pct = progress.status === "complete" ? 100 : Math.round(clamped * 100);
  const isRunning = progress.status === "running";
  const isFailed = progress.status === "failed";
  const isComplete = progress.status === "complete";
  const isCancelled = progress.status === "cancelled";

  const audio = format && format !== "mp4" ? format.toUpperCase() : "";
  let statusText = audio ? t("Exporting audio", "正在导出音频") + " · " + audio : t("Exporting video", "正在导出视频");
  if (isComplete) {
    statusText = progress.output_size != null
      ? `${t("Export complete", "导出完成")} · ${decimalSize(progress.output_size)}`
      : t("Export complete", "导出完成");
  } else if (isFailed) {
    statusText = progress.error ? errorMessage(progress.error) : t("Export failed", "导出失败");
  } else if (isCancelled) {
    statusText = t("Export cancelled", "已取消导出");
  }

  return (
    <div
      className="video-export-bar"
      data-status={progress.status}
      role={isFailed ? "alert" : "status"}
      aria-live="polite"
    >
      <div className="video-export-summary">
        <span className="video-export-icon" aria-hidden="true">
          {isRunning && <LoaderCircle className="preview-spinner" size={14} />}
          {isComplete && <Check size={14} />}
          {(isFailed || isCancelled) && <X size={14} />}
        </span>
        <span className="video-export-status-text" title={statusText}>{statusText}</span>
        {isRunning && (
          <span className="video-export-percent">{pct}%</span>
        )}
      </div>

      {isRunning && (
        <div
          className="video-export-track"
          role="progressbar"
          aria-label={audio ? t("Audio export progress", "音频导出进度") + " · " + audio : t("Video export progress", "视频导出进度")}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={pct}
        >
          <div className="video-export-fill" style={{ width: `${pct}%` }} />
        </div>
      )}

      {isRunning && (
        <div className="video-export-actions">
          {confirmingCancel ? (
            <>
              <button
                type="button"
                className="button danger small video-export-confirm-cancel"
                onClick={onConfirmCancel}
              >
                {t("Confirm cancel", "确认取消导出")}
              </button>
              <button
                type="button"
                className="button subtle small video-export-continue"
                onClick={onContinueExport}
              >
                {t("Continue export", "继续导出")}
              </button>
            </>
          ) : (
            <button
              type="button"
              className="button subtle small video-export-cancel"
              onClick={onRequestCancel}
            >
              {t("Cancel", "取消")}
            </button>
          )}
        </div>
      )}
    </div>
  );
}
