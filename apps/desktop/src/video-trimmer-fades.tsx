import { useLayoutEffect, useRef, useState } from "react";
import type { PointerEvent } from "react";
import { Undo2 } from "./icons";
import { t } from "./locale";
import type { VideoEditSegment } from "./media-viewer-types";
import { clipEnd, fadeLimit, focusClip, formatTrimTime, parseTrimTime, setFade } from "./video-trimmer";
import type { FadeEdge, Sequence } from "./video-trimmer";

export function FadeEnvelope({ clip }: { clip: VideoEditSegment }) {
  if (!clip.fade_in && !clip.fade_out) return null;
  const left = (clip.fade_in ?? 0) * 100 / clip.length;
  const right = 100 - (clip.fade_out ?? 0) * 100 / clip.length;
  return <svg className="trim-fade-curve" viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true">
    {left > 0 && <path d={"M0 92L" + left + " 9"} vectorEffect="non-scaling-stroke" />}
    {right < 100 && <path d={"M" + right + " 9L100 92"} vectorEffect="non-scaling-stroke" />}
  </svg>;
}

interface FadeProps {
  state: Sequence;
  position: number;
  onPreview: (next: Sequence | null, sec: number) => void;
  onFinish: (next: Sequence) => void;
}

type Gesture = {
  pointer: number;
  x: number;
  width: number;
  left: number;
  time: number;
  initial: Sequence;
  current: Sequence;
};

function FadeHandle({ edge, state, position, onPreview, onFinish }: FadeProps & { edge: FadeEdge }) {
  const grip = useRef<HTMLDivElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const drag = useRef<Gesture | null>(null);
  const moved = useRef(false);
  const [focused, setFocused] = useState(false);
  const [draft, setDraft] = useState<string | null>(null);
  const clip = focusClip(state);
  const incoming = edge === "fade_in";
  const value = clip[edge] ?? 0;
  const max = fadeLimit(clip, edge);
  const label = incoming ? t("Fade in", "淡入") : t("Fade out", "淡出");
  const reset = incoming ? t("Reset fade in", "重置淡入") : t("Reset fade out", "重置淡出");
  const parsed = draft === null ? null : parseTrimTime(draft);
  const valid = parsed !== null && parsed <= max;
  const editing = draft !== null;

  useLayoutEffect(() => {
    if (!editing) return;
    field.current?.focus({ preventScroll: true });
    field.current?.select();
  }, [editing]);

  // Anchor the timecode above the corner even at the very ends of the ruler.
  useLayoutEffect(() => {
    const popup = panel.current;
    const point = grip.current;
    const shell = point?.closest<HTMLElement>(".video-trimmer-track-shell");
    if (!popup || !point || !shell) return;
    const place = () => {
      const view = shell.getBoundingClientRect();
      const x = point.parentElement!.getBoundingClientRect().left;
      popup.style.visibility = !editing && (x < view.left || x > view.right) ? "hidden" : "";
      const pad = popup.offsetWidth / 2 + 3;
      popup.style.marginLeft = Math.max(view.left + pad - x, Math.min(0, view.right - pad - x)) + "px";
    };
    const observer = new ResizeObserver(place);
    observer.observe(shell);
    observer.observe(popup);
    shell.addEventListener("scroll", place);
    place();
    return () => { observer.disconnect(); shell.removeEventListener("scroll", place); };
  }, [editing, focused, value, clip.at, clip.length]);

  function close() {
    setDraft(null);
    grip.current?.focus({ preventScroll: true });
  }

  function apply(seconds: number) {
    const next = setFade(state, edge, seconds);
    if (next !== state) onFinish(next);
  }

  function down(event: PointerEvent<HTMLDivElement>) {
    if (!event.isPrimary || event.button !== 0 || drag.current) return;
    event.preventDefault();
    const el = event.currentTarget;
    const zone = el.closest<HTMLElement>(".trim-fade-zone")!;
    const shell = el.closest<HTMLElement>(".video-trimmer-track-shell")!;
    el.focus({ preventScroll: true });
    el.setPointerCapture(event.pointerId);
    moved.current = false;
    drag.current = {
      pointer: event.pointerId, x: event.clientX, width: zone.getBoundingClientRect().width,
      left: shell.scrollLeft, time: position, initial: state, current: state,
    };
    onPreview(null, position);
  }

  function update(event: PointerEvent<HTMLDivElement>) {
    const d = drag.current;
    if (!d || d.pointer !== event.pointerId || d.width <= 0) return;
    if (!moved.current && Math.abs(event.clientX - d.x) < 2) return;
    moved.current = true;
    const shell = event.currentTarget.closest<HTMLElement>(".video-trimmer-track-shell")!;
    const view = shell.getBoundingClientRect();
    if (event.clientX < view.left + 10) shell.scrollLeft -= 10;
    if (event.clientX > view.right - 10) shell.scrollLeft += 10;
    const delta = (event.clientX - d.x + shell.scrollLeft - d.left) * clip.length / d.width;
    const original = focusClip(d.initial)[edge] ?? 0;
    d.current = setFade(d.initial, edge, original + (incoming ? delta : -delta));
    const seconds = focusClip(d.current)[edge] ?? 0;
    onPreview(d.current, incoming ? clip.at + seconds : clipEnd(clip) - seconds);
  }

  function finish(event: PointerEvent<HTMLDivElement>) {
    const d = drag.current;
    if (!d || d.pointer !== event.pointerId) return;
    drag.current = null;
    if (!moved.current) return;
    if (event.type === "pointerup") onFinish(d.current);
    else onPreview(null, d.time);
  }

  return <div className="trim-fade-point" data-end={edge}
    style={{ left: (incoming ? value / clip.length : 1 - value / clip.length) * 100 + "%" }}>
    <div ref={grip} className="trim-fade-grip" tabIndex={0} role="slider" data-fade-handle={edge}
      aria-label={label} aria-valuemin={0} aria-valuemax={max} aria-valuenow={value}
      aria-valuetext={formatTrimTime(value)} title={focused || editing ? undefined : label + " · " + formatTrimTime(value)}
      onFocus={() => setFocused(true)} onBlur={() => setFocused(false)}
      onPointerDown={down} onPointerMove={update} onPointerUp={finish} onPointerCancel={finish}
      onLostPointerCapture={finish}
      onClick={event => {
        if (moved.current) return;
        if (event.detail >= 2) { apply(0); close(); }
        else setDraft(formatTrimTime(value));
      }}
      onKeyDown={event => {
        if (event.ctrlKey || event.metaKey || event.altKey || event.nativeEvent.isComposing) return;
        const step = event.shiftKey ? .01 : .001;
        switch (event.key) {
          case "ArrowRight": case "ArrowUp": apply(value + step); break;
          case "ArrowLeft": case "ArrowDown": apply(value - step); break;
          case "Delete": case "Backspace": case "Home": apply(0); break;
          case "End": apply(max); break;
          case "Enter": onPreview(null, position); setDraft(formatTrimTime(value)); break;
          default: return;
        }
        event.preventDefault();
        event.stopPropagation();
      }} />
    {(focused || editing) && <div className="trim-fade-panel" data-editing={editing || undefined} ref={panel}
      onBlur={event => {
        if (event.currentTarget.contains(event.relatedTarget)) return;
        if (valid) apply(parsed);
        setDraft(null);
      }}>
      <span>{label}</span>
      {editing ? <>
        <input ref={field} value={draft} aria-label={label} spellCheck={false} autoComplete="off"
          inputMode="decimal" maxLength={16} aria-invalid={!valid || undefined}
          title={formatTrimTime(0) + " – " + formatTrimTime(max)}
          onChange={event => setDraft(event.target.value)}
          onKeyDown={event => {
            event.stopPropagation();
            if (event.nativeEvent.isComposing) return;
            if (event.key === "Enter") {
              event.preventDefault();
              if (valid) close();
              else event.currentTarget.select();
            } else if (event.key === "Escape") {
              event.preventDefault();
              setDraft(null);
              requestAnimationFrame(() => grip.current?.focus({ preventScroll: true }));
            } else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
              event.preventDefault();
              const delta = (event.shiftKey ? .01 : .001) * (event.key === "ArrowUp" ? 1 : -1);
              setDraft(formatTrimTime(Math.min(max, Math.max(0, (valid ? parsed : value) + delta))));
            }
          }} />
        <button type="button" title={reset} aria-label={reset} onClick={() => {
          setDraft(null);
          apply(0);
          requestAnimationFrame(() => grip.current?.focus({ preventScroll: true }));
        }}><Undo2 size={14} /></button>
      </> : <time>{formatTrimTime(value)}</time>}
    </div>}
  </div>;
}

export function FadeHandles(props: FadeProps & { duration: number }) {
  const clip = focusClip(props.state);
  const zone = useRef<HTMLDivElement>(null);
  const remaining = clip.length - (clip.fade_in ?? 0) - (clip.fade_out ?? 0);
  useLayoutEffect(() => {
    const el = zone.current!;
    const measure = () => el.toggleAttribute("data-tight", el.clientWidth * remaining / clip.length < 28);
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    measure();
    return () => observer.disconnect();
  }, [clip.length, remaining]);
  return <div ref={zone} className="trim-fade-zone"
    style={{ left: clip.at / props.duration * 100 + "%", width: clip.length / props.duration * 100 + "%" }}
    onPointerDown={event => event.stopPropagation()} onPointerMove={event => event.stopPropagation()}
    onPointerUp={event => event.stopPropagation()} onPointerCancel={event => event.stopPropagation()}>
    <FadeHandle edge="fade_in" {...props} />
    <FadeHandle edge="fade_out" {...props} />
  </div>;
}
