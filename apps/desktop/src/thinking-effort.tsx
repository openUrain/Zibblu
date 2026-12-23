import { useId, useRef, useState, type PointerEvent } from "react";
import { LoaderCircle } from "./icons";
import { t } from "./locale";
import { useDelayedStatus } from "./use-delayed-status";

function effortLabel(value: string) {
  switch (value) {
    case "auto": return t("Model default", "模型默认");
    case "none": return t("Off", "关闭");
    case "low": return t("Low", "低");
    case "medium": return t("Medium", "中");
    case "high": return t("High", "高");
    case "max": return t("Max", "最高");
    default: return value;
  }
}

function Gauge({ degrees }: { degrees: number }) {
  return <svg className="effort-gauge" viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"
    fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round">
    <path d="M4.3 18.2a9.25 9.25 0 1 1 15.4 0" />
    <path d="M5.7 12.9h1M8 8l.7.8M12 6.6v1M16 8l-.7.8M18.3 12.9h-1" strokeWidth="1.45" />
    <g style={{ transform: "rotate(" + degrees + "deg)" }}>
      <path d="M12 14.2V9.5" strokeWidth="2.1" />
      <circle cx="12" cy="14.2" r="2" fill="currentColor" stroke="none" />
    </g>
  </svg>;
}

// Clamp captured drags to the track. Ease into each detent without making
// the knob jump when the pointer leaves its magnetic range.
export function effortPosition(fraction: number, last: number) {
  const position = Math.max(0, Math.min(1, fraction)) * last;
  const nearest = Math.round(position);
  const distance = position - nearest;
  return nearest + distance * Math.min(1, Math.abs(distance) / .18);
}

export function ThinkingEffort({ efforts, effort, busy, save }: {
  efforts: string[]; effort: string | null; busy: boolean; save: (effort: string) => Promise<void>;
}) {
  const id = useId();
  const trigger = useRef<HTMLButtonElement>(null);
  const slider = useRef<HTMLDivElement>(null);
  const card = useRef<HTMLDivElement>(null);
  const rail = useRef<HTMLDivElement>(null);
  const drag = useRef<{ pointer: number; position: number } | null>(null);
  const [preview, setPreview] = useState<number>();
  const [saving, setSaving] = useState<string>();
  const slow = useDelayedStatus(!!saving);
  if (!efforts.length) return null;
  const last = efforts.length - 1;
  const selected = Math.max(0, efforts.indexOf(saving ?? effort ?? efforts[0]));
  const position = preview ?? selected;
  const index = Math.round(position);
  const fraction = last ? position / last : .5;
  const rotation = (fraction - .5) * 138;
  const label = t("Thinking effort", "思考强度");
  const value = effortLabel(efforts[index]);
  const title = label + " · " + value;
  const locked = busy || !!saving;

  function cancel() {
    drag.current = null;
    setPreview(undefined);
  }
  function commit(next: number) {
    cancel();
    if (locked || next === selected || !efforts[next]) return;
    setSaving(efforts[next]);
    void save(efforts[next]).finally(() => setSaving(undefined));
  }
  function move(event: PointerEvent<HTMLDivElement>) {
    const surface = event.currentTarget;
    const active = drag.current;
    if (locked || !event.isPrimary || (active && active.pointer !== event.pointerId)) return;
    if (!active && (event.type !== "pointerdown" || event.button !== 0)) return;
    const rect = rail.current?.getBoundingClientRect();
    if (!rect?.width) return;
    const position = effortPosition((event.clientX - rect.left) / rect.width, last);
    if (!active) surface.setPointerCapture(event.pointerId);
    drag.current = { pointer: event.pointerId, position };
    setPreview(position);
  }

  return <div className="builtin-effort">
    <button type="button" ref={trigger} className="builtin-effort-button" popoverTarget={id}
      disabled={busy && !saving} aria-label={title} title={title} aria-busy={!!saving}>
      {slow ? <LoaderCircle className="preview-spinner" size={18} aria-hidden="true" />
        : <Gauge degrees={rotation} />}
    </button>
    <div className="builtin-effort-popover" id={id} popover="auto" role="group" ref={card}
      aria-label={label} data-dragging={preview !== undefined || undefined}
      onToggle={event => {
        if (event.newState === "open") slider.current?.focus({ preventScroll: true });
        else cancel();
      }}>
      <output aria-hidden="true">{title}</output>
      <div className="effort-slider" ref={slider} role="slider" tabIndex={0}
        aria-label={label} aria-valuemin={1} aria-valuemax={efforts.length} aria-valuenow={index + 1}
        aria-valuetext={value} aria-disabled={locked}
        onBlur={cancel} onPointerDown={move} onPointerMove={move}
        onPointerCancel={cancel} onLostPointerCapture={event => { if (drag.current?.pointer === event.pointerId) cancel(); }}
        onPointerUp={event => {
          if (drag.current?.pointer !== event.pointerId) return;
          move(event);
          commit(Math.round(drag.current.position));
        }}
        onKeyDown={event => {
          const key = event.key;
          if (key === "Enter" || key === "Escape" || key === " ") {
            event.preventDefault();
            cancel();
            card.current?.hidePopover();
            trigger.current?.focus({ preventScroll: true });
            return;
          }
          const step = key === "ArrowUp" || key === "ArrowRight" ? 1 : key === "ArrowDown" || key === "ArrowLeft" ? -1 : 0;
          if (!step && key !== "Home" && key !== "End") return;
          event.preventDefault();
          commit(key === "Home" ? 0 : key === "End" ? last : index + step);
        }}>
        <div ref={rail} className="effort-rail" aria-hidden="true">
          <div className="effort-fill" style={{ width: fraction * 100 + "%" }} />
          {efforts.map((item, i) => <i key={item} className={i <= position ? "passed" : undefined}
            style={{ left: (last ? i / last : .5) * 100 + "%" }} />)}
          <div className="effort-knob" style={{ left: fraction * 100 + "%" }} />
        </div>
      </div>
    </div>
  </div>;
}
