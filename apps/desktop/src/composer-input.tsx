import { useEffect, useLayoutEffect, useRef } from "react";
import type { ComponentPropsWithoutRef, MouseEventHandler, ReactNode, RefObject } from "react";
import { FloatingField } from "./floating-field";
import { ArrowRight, ArrowUp, LoaderCircle, Plus } from "./icons";
import { t } from "./locale";
import { desktop, fullClient, mobile } from "./platform";
import { useDelayedStatus } from "./use-delayed-status";

// The native Windows file offer belongs to this keystroke only. A later paste
// (including one from the browser menu) must not reread an unrelated clipboard.
export function useClipboardFileCheck() {
  const clipboard = useRef<Promise<boolean> | undefined>(undefined);
  useLayoutEffect(() => {
    const release = () => { clipboard.current = undefined; };
    window.addEventListener("keyup", release);
    window.addEventListener("blur", release);
    return () => {
      window.removeEventListener("keyup", release);
      window.removeEventListener("blur", release);
    };
  }, []);
  return clipboard;
}

type AttachAction = {
  label: string;
  title?: string;
  expanded?: boolean;
  disabled: boolean;
  onClick: MouseEventHandler<HTMLButtonElement>;
};

type Editor = Pick<ComponentPropsWithoutRef<"textarea">,
  "id" | "readOnly" | "onChange" | "onPaste" | "onContextMenu" | "onKeyDown" |
  "aria-autocomplete" | "aria-controls" | "aria-activedescendant">;

type Props = Editor & {
  value: string;
  label: string;
  shortLabel?: string;
  inputRef?: RefObject<HTMLTextAreaElement | null>;
  sendLabel: string;
  sendDisabled: boolean;
  sending: boolean;
} & (
  | { variant: "chat"; attach: AttachAction; children?: never }
  | { variant: "assistant"; attach: AttachAction; children?: ReactNode }
  | { variant: "private" | "scope"; attach?: never; children?: never }
);

function syncEdges(editor: HTMLTextAreaElement) {
  const { scrollTop, scrollHeight, clientHeight } = editor;
  editor.toggleAttribute("data-clipped-top", scrollTop > 0);
  editor.toggleAttribute("data-clipped-bottom", scrollHeight - clientHeight - scrollTop > 1);
}

function responsiveLabel(label: string, short?: string) {
  return !short || short === label ? label : <>
    <span className="composer-label-full">{label}</span>
    <span className="composer-label-short">{short}</span>
  </>;
}

// Presentation and input behavior are shared. Drafts, attachments and permission
// checks stay with their owners, in particular private text never joins an AI draft.
export function ComposerInput({
  variant, attach, label, shortLabel, value, inputRef, sendLabel, sendDisabled, sending, children, onKeyDown, ...editor
}: Props) {
  const fallback = useRef<HTMLTextAreaElement>(null);
  const ref = inputRef ?? fallback;
  const pending = useDelayedStatus(sending);
  const separate = variant === "private";
  const scope = variant === "scope";
  const assistant = variant === "assistant";

  useLayoutEffect(() => {
    if (ref.current) syncEdges(ref.current);
  }, [value, ref]);

  useEffect(() => {
    const node = ref.current;
    if (!node) return;
    const observer = new ResizeObserver(() => syncEdges(node));
    observer.observe(node);
    return () => observer.disconnect();
  }, [ref]);

  const layout = separate ? "composer-box" : "composer-input" +
    (assistant ? " builtin-composer-input" : scope ? " ai-composer" : "");
  // The legend and visible label share the same responsive content. Keep the
  // complete accessible name when just the short visual label fits.
  const caption = responsiveLabel(label, shortLabel);
  return <div className={layout}>
    {attach && <button type="button" className={"icon-button composer-plus" + (assistant ? " builtin-attach-button" : "")}
      aria-label={attach.label} title={attach.title ?? attach.label} disabled={attach.disabled}
      aria-haspopup={attach.expanded === undefined ? undefined : "menu"} aria-expanded={attach.expanded}
      onClick={attach.onClick}>
      <Plus size={20} aria-hidden="true" />
    </button>}
    <FloatingField multiline sharedOutline={!separate} ref={ref} label={caption} value={value}
      aria-label={shortLabel ? label : undefined}
      className="composer-text" rows={assistant && !fullClient ? 2 : 1}
      autoComplete={separate ? "off" : undefined} spellCheck={separate ? false : undefined}
      onScroll={event => syncEdges(event.currentTarget)}
      onKeyDown={event => {
        if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
        onKeyDown?.(event);
        if (mobile || event.defaultPrevented || event.key !== "Enter" || event.shiftKey) return;
        event.preventDefault();
        if (!event.repeat && !sendDisabled && !sending) event.currentTarget.form?.requestSubmit();
      }} {...editor} />
    {assistant && <div className="composer-tools">{children}</div>}
    <button className={"button primary send-button" + (scope ? "" : " send-icon-button")} type="submit"
      disabled={sendDisabled || sending} aria-label={sendLabel} title={sendLabel}
      aria-busy={sending} aria-keyshortcuts={desktop ? "Enter" : undefined}>
      {scope ? <>{responsiveLabel(t("Choose what to include", "选择范围"), t("Context", "选择范围"))}<ArrowRight size={16} /></>
        : pending ? <LoaderCircle className="preview-spinner" size={18} aria-hidden="true" />
          : <ArrowUp size={20} aria-hidden="true" />}
    </button>
  </div>;
}
