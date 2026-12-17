import { useEffect, type RefObject } from "react";

/**
 * The trigger and its flyout share a root. Some native focus transfers have
 * no relatedTarget, even when moving between options. Dismiss on a confirmed
 * outside target or an actual window blur, leaving the next click intact.
 */
export function usePopupDismiss(
  open: boolean,
  root: RefObject<HTMLElement | null>,
  setOpen: (value: false) => void,
) {
  useEffect(() => {
    if (!open) return;
    const dismiss = () => setOpen(false);
    function outside(event: Event) {
      const panel = root.current;
      if (panel && !event.composedPath().includes(panel)) dismiss();
    }
    window.addEventListener("pointerdown", outside, true);
    window.addEventListener("focusin", outside, true);
    window.addEventListener("blur", dismiss);
    return () => {
      window.removeEventListener("pointerdown", outside, true);
      window.removeEventListener("focusin", outside, true);
      window.removeEventListener("blur", dismiss);
    };
  }, [open, root, setOpen]);
}
