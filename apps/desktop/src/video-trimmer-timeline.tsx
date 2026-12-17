import { memo, useEffect, useEffectEvent, useLayoutEffect, useRef, useState } from "react";
import type { PointerEvent } from "react";
import { useMenu } from "./context-menu";
import type { MenuItem } from "./context-menu";
import { t } from "./locale";
import type { VideoEditSegment } from "./media-viewer-types";
import { audioGain, clipEnd, clipLimits, cutRate, focusClip, formatTrimTime, moveClip, rulerInterval, snapTime, sourceEnd, trimClip } from "./video-trimmer";
import type { Sequence, Track, TrimEdge } from "./video-trimmer";

import { FadeEnvelope, FadeHandles } from "./video-trimmer-fades";

export type TrimControl = TrimEdge | "playhead";

type Drag = {
  pointerId: number;
  target: TrimControl | "move" | "pan";
  panned?: boolean;
  initial: Sequence;
  current: Sequence;
  initialTime: number;
  x: number;
  offset: number;
};

const Filmstrip = memo(function Filmstrip({ frames, clip, duration }: {
  frames: string[]; clip: VideoEditSegment; duration: number;
}) {
  // Keep thumbnails in source time when the clip moves or its ends are trimmed.
  const step = duration / frames.length;
  return <div className="video-trimmer-thumbs" aria-hidden="true">
    {frames.map((src, index) => {
      const start = Math.max(clip.source, index * step);
      const end = Math.min(sourceEnd(clip), (index + 1) * step);
      if (end <= start) return null;
      return <img key={index} src={src} alt="" draggable={false}
        style={{ width: (end - start) / clip.length * 100 + "%" }} />;
    })}
  </div>;
});

const Waveform = memo(function Waveform({ peaks, clip, duration }: {
  peaks?: number[]; clip: VideoEditSegment; duration: number;
}) {
  if (!peaks?.length) return null;
  const start = clip.source / duration * peaks.length;
  const width = clip.length / duration * peaks.length;
  const first = Math.floor(start);
  const samples = peaks.slice(first, Math.ceil(start + width));
  const d = samples.map((n, i) => {
    const at = clip.at + ((first + i + .5 - start) / width) * clip.length;
    const value = Math.round(Math.min(1, Math.max(0, n)) * audioGain(clip, at) * 100);
    return "M" + (first + i + .5) + " " + -value + "V" + value;
  }).join("");
  return <svg className="trim-waveform" viewBox={start + " -100 " + width + " 200"}
    preserveAspectRatio="none" aria-hidden="true">
    <path d={d} fill="none" stroke="currentColor" strokeWidth=".95" />
  </svg>;
});

const Ruler = memo(function Ruler({ duration }: { duration: number }) {
  const track = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(0);
  useLayoutEffect(() => {
    const el = track.current!;
    const measure = () => setWidth(el.clientWidth);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);
  const interval = rulerInterval(duration, width);
  const count = Math.max(1, Math.ceil(duration / interval));
  const spacing = duration > 0 ? interval / duration * 100 : 100;

  return <div className="trim-ruler" ref={track} aria-hidden="true">
    {Array.from({ length: count }, (_, i) => {
      const stamp = formatTrimTime(i * interval);
      return <span key={i} style={{ left: i * spacing + "%", width: spacing + "%" }}>
        {i && (100 - i * spacing) * width / 100 < 70 ? "" :
          interval >= 1 ? stamp.slice(0, -4) : stamp.replace(/0{1,2}$/, "")}
      </span>;
    })}
  </div>;
});

interface TimelineProps {
  state: Sequence;
  duration: number;
  position: number;
  frames: string[];
  peaks?: number[];
  hasAudio: boolean;
  fps: number;
  zoom: number;
  onZoom: (direction: -1 | 1) => boolean;
  onPreview: (next: Sequence | null, sec: number) => void;
  onFinish: (next: Sequence) => void;
  onMenu: (state: Sequence, time: number) => MenuItem[];
}

export function TrimTimeline({ state, duration, position, frames, peaks, hasAudio, fps, zoom,
  onZoom, onPreview, onFinish, onMenu }: TimelineProps) {
  const viewport = useRef<HTMLDivElement>(null);
  const track = useRef<HTMLDivElement>(null);
  const drag = useRef<Drag | null>(null);
  const { plan, selected } = state;
  const ratio = (sec: number) => sec / duration * 100;
  const lastZoom = useRef(zoom);
  const zoomAnchor = useRef<{ ratio: number; offset: number } | null>(null);
  const open = useMenu();

  useLayoutEffect(() => {
    track.current?.querySelector<HTMLElement>('[data-trim-handle="start"]')?.focus({ preventScroll: true });
  }, []);

  // Free panning while paused must not snap back to the previous playhead.
  useLayoutEffect(() => {
    const shell = viewport.current!;
    const el = track.current!;
    const center = lastZoom.current !== zoom;
    lastZoom.current = zoom;
    const anchor = zoomAnchor.current;
    zoomAnchor.current = null;
    if (zoom === 1 || drag.current || el.querySelector(".trim-fade-grip:active")) return;
    if (center && anchor) {
      shell.scrollLeft = el.offsetLeft + anchor.ratio * el.clientWidth - anchor.offset;
      return;
    }
    const x = position / duration * el.clientWidth;
    const visible = shell.clientWidth - 2 * el.offsetLeft;
    if (center || x < shell.scrollLeft - 1 || x > shell.scrollLeft + visible + 1) {
      shell.scrollLeft = x - visible / 2;
    }
  }, [duration, zoom, position]);

  const wheel = useEffectEvent((event: WheelEvent) => {
    if (drag.current) return;
    const shell = viewport.current!;
    const delta = Math.abs(event.deltaX) > Math.abs(event.deltaY) ? event.deltaX : event.deltaY;
    if (!delta) return;
    if (event.ctrlKey || event.altKey) {
      event.preventDefault();
      if (onZoom(delta < 0 ? 1 : -1)) {
        zoomAnchor.current = {
          ratio: pointerTime(event.clientX) / duration,
          offset: event.clientX - shell.getBoundingClientRect().left,
        };
      }
    } else if (zoom > 1) {
      const distance = event.deltaMode === 1 ? delta * 16 : event.deltaMode === 2 ? delta * shell.clientWidth : delta;
      const before = shell.scrollLeft;
      shell.scrollLeft += distance;
      if (shell.scrollLeft !== before) event.preventDefault();
    }
  });

  useEffect(() => {
    const shell = viewport.current!;
    const scroll = (event: WheelEvent) => wheel(event);
    shell.addEventListener("wheel", scroll, { passive: false });
    return () => shell.removeEventListener("wheel", scroll);
  }, []);

  function pointerTime(clientX: number) {
    const box = track.current!.getBoundingClientRect();
    return (clientX - box.left) / Math.max(box.width, 1) * duration;
  }

  function move(d: Drag, clientX: number) {
    if (d.target === "pan") {
      if (!d.panned && Math.abs(clientX - d.x) < 4) return;
      d.panned = true;
      viewport.current!.scrollLeft = d.offset + d.x - clientX;
      return;
    }
    const time = pointerTime(clientX) - d.offset;
    if (d.target === "playhead") {
      onPreview(null, snapTime(time, cutRate(d.initial, fps), duration));
      return;
    }
    if (d.target === "move") {
      if (d.current === d.initial && Math.abs(clientX - d.x) < 4) return;
      d.current = moveClip(d.initial, snapTime(time, cutRate(d.initial, fps), duration), duration);
      const clip = focusClip(d.current);
      onPreview(d.current, Math.min(clipEnd(clip), Math.max(clip.at, clip.at + d.offset)));
      return;
    }
    const initial = focusClip(d.initial);
    const sourceTime = initial.source + time - initial.at;
    d.current = trimClip(d.initial, d.target, sourceTime, duration, fps);
    const clip = focusClip(d.current);
    onPreview(d.current, d.target === "start" ? clip.at : clipEnd(clip));
  }

  const panFrame = useRef(0);
  const stopPan = () => cancelAnimationFrame(panFrame.current);
  useEffect(() => stopPan, []);

  function down(event: PointerEvent<HTMLDivElement>) {
    const middle = event.button === 1 && zoom > 1;
    if (!event.isPrimary || (event.button !== 0 && !middle) || drag.current) return;
    const shell = event.currentTarget;
    if (event.clientY >= shell.getBoundingClientRect().top + shell.clientHeight) return;
    const el = (event.target as Element).closest<HTMLElement>("[data-trim-handle], [data-trim-clip]");
    const pan = middle || (zoom > 1 && event.pointerType === "touch" && !el);
    const target = pan ? "pan" : (el?.dataset.trimHandle ?? (el ? "move" : "playhead")) as Drag["target"];
    const node = el ?? track.current!.querySelector<HTMLElement>('[data-trim-handle="playhead"]')!;
    event.preventDefault();
    node.focus({ preventScroll: true });
    const initial = target === "move" ? { ...state, selected: {
      track: node.dataset.trimClip as Track, index: Number(node.dataset.index),
    } } : state;
    const clip = focusClip(initial);
    const time = pointerTime(event.clientX);
    const offset = pan ? shell.scrollLeft : target === "playhead" ? 0 : time - (target === "end" ? clipEnd(clip) : clip.at);
    shell.setPointerCapture(event.pointerId);
    drag.current = { pointerId: event.pointerId, target, initial, current: initial, initialTime: position, x: event.clientX, offset };
    if (pan) onPreview(null, position);
    else if (target === "move") onPreview(initial, snapTime(time, cutRate(initial, fps), duration));
    else if (target === "playhead") move(drag.current, event.clientX);
    else onPreview(initial, target === "end" ? clipEnd(clip) : clip.at);
  }

  function update(event: PointerEvent<HTMLDivElement>) {
    const d = drag.current;
    if (!d || d.pointerId !== event.pointerId) return;
    stopPan();
    const { currentTarget: shell, clientX } = event;
    move(d, clientX);
    if (zoom === 1 || d.target === "pan") return;
    const bounds = shell.getBoundingClientRect();
    const gutter = track.current!.offsetLeft;
    const step = clientX < bounds.left + gutter ? -12 : clientX > bounds.right - gutter ? 12 : 0;
    if (!step) return;
    const pan = () => {
      if (drag.current !== d) return;
      const from = shell.scrollLeft;
      shell.scrollLeft += step;
      if (from === shell.scrollLeft) return;
      move(d, clientX);
      panFrame.current = requestAnimationFrame(pan);
    };
    panFrame.current = requestAnimationFrame(pan);
  }

  function finish(event: PointerEvent<HTMLDivElement>) {
    const d = drag.current;
    if (!d || d.pointerId !== event.pointerId) return;
    stopPan();
    drag.current = null;
    if (event.type === "pointerup") {
      if (d.target === "pan") {
        if (!d.panned) onPreview(null, snapTime(pointerTime(d.x), cutRate(d.initial, fps), duration));
      } else if (d.target !== "playhead") onFinish(d.current);
    } else {
      onPreview(null, d.initialTime);
    }
  }

  function slider(target: TrimControl, label: string, sec: number) {
    const { low, high } = target === "playhead" ? { low: 0, high: duration } : clipLimits(state, target, duration, fps);
    return {
      role: "slider",
      tabIndex: 0,
      "data-trim-handle": target,
      "aria-label": label,
      "aria-valuemin": Number(low.toFixed(3)),
      "aria-valuemax": Number(high.toFixed(3)),
      "aria-valuenow": Number(sec.toFixed(3)),
      "aria-valuetext": formatTrimTime(sec),
    };
  }

  function lane(kind: Track) {
    const here = kind === selected.track;
    const active = focusClip(state);
    const caption = kind === "video" ? "V1" : "A1";
    return <div className={"trim-lane trim-" + kind} data-muted={kind === "audio" && plan.muted || undefined}>
      {plan[kind].map((clip, index) => {
        const next = { ...state, selected: { track: kind, index } };
        const title = caption + " · " + (index + 1) + "  " + formatTrimTime(clip.source) + " – " + formatTrimTime(sourceEnd(clip))
          + (kind === "audio" && peaks?.length === 0 ? " · " + t("Waveform unavailable", "暂时无法显示波形") : "");
        const activeClip = (plan.linked || here) && index === selected.index;
        const menu = (el: HTMLElement, point?: { x: number; y: number }) => {
          el.focus({ preventScroll: true });
          const time = point ? snapTime(pointerTime(point.x), cutRate(next, fps), duration) : position;
          open(el, onMenu(next, time), point);
        };
        return <button type="button" key={index} data-trim-clip={kind} data-index={index}
          className="trim-clip" title={title} aria-label={title} aria-pressed={activeClip}
          style={{ left: ratio(clip.at) + "%", width: ratio(clip.length) + "%" }}
          onClick={event => { if (!event.detail) onFinish(next); }}
          onContextMenu={event => {
            event.preventDefault();
            event.stopPropagation();
            menu(event.currentTarget, event.clientX || event.clientY ? { x: event.clientX, y: event.clientY } : undefined);
          }}
          onKeyDown={event => {
            if (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10")) {
              event.preventDefault();
              menu(event.currentTarget);
            }
          }}>
          {kind === "video" ? <Filmstrip frames={frames} clip={clip} duration={duration} />
            : <><Waveform peaks={peaks} clip={clip} duration={duration} /><FadeEnvelope clip={clip} /></>}
        </button>;
      })}
      {here && kind === "audio" && <FadeHandles key={selected.index} state={state} duration={duration}
        position={position} onPreview={onPreview} onFinish={onFinish} />}
      {here && (["start", "end"] as const).map(edge => <div key={edge}
        className={"video-trimmer-handle video-trimmer-handle-" + edge}
        style={{ left: ratio(edge === "start" ? active.at : clipEnd(active)) + "%" }}
        {...slider(edge, edge === "start" ? t("Trim start", "裁剪起点") : t("Trim end", "裁剪终点"),
          edge === "start" ? active.source : sourceEnd(active))}>
        <span className="video-trimmer-handle-grip" aria-hidden="true" />
      </div>)}
    </div>;
  }

  return <div ref={viewport} className="video-trimmer-track-shell" onPointerDown={down} onPointerMove={update}
    onPointerUp={finish} onPointerCancel={finish} onLostPointerCapture={finish}>
    <div className="trim-scale" style={{ width: zoom * 100 + "%" }}>
      <div ref={track} className="video-trimmer-track">
        <Ruler duration={duration} />
        {lane("video")}
        {hasAudio && lane("audio")}
        <div className="video-trimmer-playhead" style={{ left: ratio(position) + "%" }}
          {...slider("playhead", t("Playback position", "播放位置"), position)}>
          <span className="video-trimmer-playhead-head" />
        </div>
      </div>
    </div>
  </div>;
}
