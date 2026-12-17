import { ChevronDown } from "./icons";
import { useEffect, useId, useRef, useState } from "react";
import type { ReactNode } from "react";
import { usePopupDismiss } from "./use-popup-dismiss";

type Choice = { label: string; icon?: ReactNode; run: () => void };

export function MediaSplitButton({ label, menuLabel, children, choices, run, disabled, pressed, className = "" }: {
  label: string; menuLabel: string; children: ReactNode; choices: Choice[]; run: () => void;
  disabled?: boolean; pressed?: boolean; className?: string;
}) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const toggle = useRef<HTMLButtonElement>(null);
  const options = useRef<HTMLDivElement>(null);
  const lastOnOpen = useRef(false);
  const id = useId();

  usePopupDismiss(open && !disabled, root, setOpen);
  useEffect(() => {
    if (!open || disabled) return;
    options.current?.querySelector<HTMLButtonElement>(lastOnOpen.current ? "button:last-child" : "button")?.focus();
    lastOnOpen.current = false;
  }, [disabled, open]);

  function dismiss() {
    setOpen(false);
    toggle.current?.focus();
  }

  return <div ref={root} className={`media-split-button ${className}`}
    onKeyDown={event => {
      if (event.key === "Escape" && open) {
        event.preventDefault();
        event.stopPropagation();
        dismiss();
        return;
      }
      const down = event.key === "ArrowDown";
      const up = event.key === "ArrowUp";
      if ((down || up) && event.target === toggle.current && !open) {
        event.preventDefault();
        lastOnOpen.current = up;
        setOpen(true);
        return;
      }
      if (open && (down || up || event.key === "Home" || event.key === "End")) {
        event.preventDefault();
        const items = Array.from(options.current!.querySelectorAll("button"));
        const index = items.findIndex(item => item === event.target);
        const next = event.key === "Home" ? 0 : event.key === "End" ? items.length - 1
          : (index + (up ? -1 : 1) + items.length) % items.length;
        items[next]?.focus();
      }
    }}>
    <button type="button" aria-label={label} title={label} aria-pressed={pressed}
      disabled={disabled} onClick={() => { setOpen(false); run(); }}>{children}</button>
    <button ref={toggle} type="button" className="media-split-toggle" aria-label={menuLabel} title={menuLabel}
      aria-controls={id} aria-expanded={open && !disabled} disabled={disabled || choices.length === 0}
      onClick={() => setOpen(value => !value)}><ChevronDown size={14} aria-hidden /></button>
    <div id={id} ref={options} role="group" aria-label={menuLabel} className="media-split-options" hidden={!open || disabled}>
      {choices.map(choice => <button key={choice.label} type="button" aria-current={pressed && choice.label === label} onClick={() => {
        dismiss();
        choice.run();
      }}>{choice.icon}{choice.label}</button>)}
    </div>
  </div>;
}
