import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useLayoutEffect, useRef, useSyncExternalStore } from "react";
import { android, ipad, mobile } from "./platform";

export { ios } from "./platform";
export const phone = mobile && !ipad;
const regularWidth = window.matchMedia("(min-width: 700px)");
const backActions = new Map<() => void, number>();

function subscribeWidth(update: () => void) {
  if (!ipad && !android) return () => {};
  regularWidth.addEventListener("change", update);
  return () => regularWidth.removeEventListener("change", update);
}

export function useMobileSplit() {
  return useSyncExternalStore(subscribeWidth, () => (ipad || android) && regularWidth.matches);
}

function requestLayout(backEnabled?: boolean) {
  void invoke("ios_layout", { backEnabled }).catch(() => {});
}

export function useMobileBack(action: (() => void) | undefined, priority = 0) {
  const current = useRef(action);
  current.current = action;
  const enabled = !!action;
  useLayoutEffect(() => {
    if (!mobile || !enabled) return;
    const back = () => current.current?.();
    backActions.set(back, priority);
    if (backActions.size === 1) requestLayout(true);
    return () => {
      backActions.delete(back);
      if (backActions.size === 0) requestLayout(false);
    };
  }, [enabled, priority]);
}

export function setupMobileLayout() {
  if (!mobile) return;
  const root = document.documentElement;
  root.classList.add("mobile");
  if (android) {
    root.classList.add("android");
    window.addEventListener("zibblu-android-back", dispatchBack);
    return;
  }
  void listen<[number, number]>("ios-input-layout", ({ payload: [inset, textScale] }) => {
    root.style.setProperty("--keyboard-inset", inset + "px");
    root.style.setProperty("--ios-text-scale", String(textScale));
    root.classList.toggle("mobile-keyboard", inset > 0);
    if (inset > 0 && document.activeElement instanceof HTMLElement && document.activeElement.matches("input, textarea, select")) {
      const field = document.activeElement;
      const scroll = field.closest(".profile-content, .dialog-page-body, .settings-detail, .signin");
      if (scroll) requestAnimationFrame(() => {
        if (document.activeElement !== field) return;
        const bounds = scroll.getBoundingClientRect();
        const rect = field.getBoundingClientRect();
        if (rect.bottom > bounds.bottom - 12) scroll.scrollTop += rect.bottom - bounds.bottom + 12;
      });
    }
  }).then(() => requestLayout(backActions.size > 0));
  void listen("ios-back", dispatchBack);
  window.addEventListener("resize", () => requestLayout());
}

function dispatchBack() {
  let best: (() => void) | undefined;
  let priority = -Infinity;
  for (const [handler, rank] of backActions) {
    if (rank >= priority) {
      best = handler;
      priority = rank;
    }
  }
  best?.();
}
