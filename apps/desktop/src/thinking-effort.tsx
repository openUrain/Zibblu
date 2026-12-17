import { useId, useRef, useState } from "react";
import { SegmentedControl } from "./common";
import { ChevronDown, LoaderCircle } from "./icons";
import { t } from "./locale";
import { useDelayedStatus } from "./use-delayed-status";

function effortLabel(value: string) {
  switch (value) {
    case "low": return t("Low", "低");
    case "medium": return t("Medium", "中");
    case "high": return t("High", "高");
    case "max": return t("Max", "最高");
    default: return value;
  }
}

function EffortArcs({ level }: { level: number }) {
  return <svg className="effort-arcs" viewBox="0 0 24 24" width="18" height="18" aria-hidden="true"
    fill="none" stroke="currentColor" strokeWidth="2.3" strokeLinecap="round">
    <path d="M3 9Q12 .5 21 9" opacity={level >= 3 ? 1 : .2} />
    <path d="M4 14Q12 6.5 20 14" opacity={level >= 2 ? 1 : .2} />
    <path d="M5 19Q12 12.5 19 19" />
  </svg>;
}

export function ThinkingEffort({ efforts, effort, busy, save }: {
  efforts: string[]; effort: string | null; busy: boolean; save: (effort: string) => Promise<void>;
}) {
  const id = useId();
  const trigger = useRef<HTMLButtonElement>(null);
  const [preview, setPreview] = useState<string>();
  const slow = useDelayedStatus(!!preview);
  if (!efforts.length) return null;
  const current = preview ?? effort ?? efforts[0];
  const label = t("Thinking effort", "思考强度");
  const title = label + " · " + effortLabel(current);
  return <div className="builtin-effort">
    <button type="button" ref={trigger} className="builtin-effort-button" popoverTarget={id}
      disabled={busy && !preview} aria-label={title} title={title} aria-busy={!!preview}>
      {slow ? <LoaderCircle className="preview-spinner" size={18} aria-hidden="true" />
        : <EffortArcs level={efforts.indexOf(current) + 1} />}
      <span>{effortLabel(current)}</span>
      <ChevronDown size={12} aria-hidden="true" />
    </button>
    <div className="builtin-effort-popover" id={id} popover="auto" role="group" aria-label={label}
      onToggle={event => {
        if (event.newState === "open") event.currentTarget.querySelector<HTMLInputElement>("input:checked")?.focus({ preventScroll: true });
      }} onKeyDown={event => {
        if (event.key !== "Enter") return;
        event.preventDefault();
        event.currentTarget.hidePopover();
        trigger.current?.focus({ preventScroll: true });
      }}>
      <span className="builtin-effort-heading" aria-hidden="true">{label}</span>
      <SegmentedControl label={label} value={current} disabled={busy && !preview}
        options={efforts.map((value, index) => ({
          value, label: effortLabel(value), icon: <EffortArcs level={index + 1} />,
        }))}
        onChange={next => {
          if (busy || preview || next === effort) return;
          setPreview(next);
          void save(next).finally(() => setPreview(undefined));
        }} />
    </div>
  </div>;
}
