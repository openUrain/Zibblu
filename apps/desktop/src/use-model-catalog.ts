import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { type RefObject, useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { ai, hasCatalog, type PlatformQuota } from "./ai-api";
import { noticeAccepted } from "./ai-terms";
import { windows } from "./platform";
import { errorMessage } from "./api";
import { appLanguage } from "./locale";

// A single native session cache serves the assistant and the separate Settings webview.
// The renderer only holds the current view, never a previous login's quota.
export function useModelCatalog(server: string, owner: string, panel: RefObject<HTMLElement | null>) {
  const language = appLanguage();
  const [quota, setQuota] = useState<PlatformQuota>();
  const [initializing, setInitializing] = useState(hasCatalog(server));
  const [loading, setLoading] = useState(false);
  const [failure, setFailure] = useState("");
  const order = useRef(0);
  const reading = useRef(false);
  const official = hasCatalog(server);

  useLayoutEffect(() => {
    setQuota(undefined);
    setInitializing(hasCatalog(server));
    setFailure("");
    setLoading(false);
    return () => { order.current++; };
  }, [server, owner]);

  const refresh = useCallback(async (force = false) => {
    if (!official) return;
    const ticket = ++order.current;
    reading.current = true;
    setFailure("");
    if (force) setLoading(true);
    try {
      // Windows checks the installation receipt in the native catalog command.
      if ((!windows && !await noticeAccepted(language)) || ticket !== order.current) return;
      const live = await ai.quota(owner, force);
      if (ticket === order.current) setQuota(live);
    } catch (error) {
      if (ticket === order.current) {
        // Keep the model choices, but avoid displaying a balance that may
        // predate a completed request or the weekly reset.
        setQuota(previous => previous && {
          ...previous, remaining_percent: undefined, product_remaining_percent: undefined,
          reservation_pending: undefined, product_reservation_pending: undefined,
        });
        setFailure(errorMessage(error));
      }
    } finally {
      if (ticket === order.current) {
        reading.current = false;
        setInitializing(false);
        setLoading(false);
      }
    }
  }, [official, owner, language]);

  useEffect(() => {
    if (!official) return;
    let active = true;
    const label = getCurrentWindow().label;
    const stop = listen<string | null>("zibblu-ai-catalog-changed", event => {
      if (active && event.payload !== label) void refresh();
    });
    const ready = listen("zibblu-ai-notice-ready", () => { if (active) void refresh(); });
    setLoading(true);
    void refresh();
    return () => {
      active = false;
      order.current++;
      void stop.then(unlisten => unlisten());
      void ready.then(unlisten => unlisten());
    };
  }, [official, refresh]);

  // Other products can use the same allowance. Reuse the native 60s cache
  // only on visible quota screens that already passed the initial checks.
  const watchQuota = official && !!quota;
  useEffect(() => {
    if (!watchQuota) return;
    const refreshVisible = () => {
      if (document.visibilityState === "visible" && document.hasFocus()
          && panel.current?.getClientRects().length && !reading.current) void refresh();
    };
    const timer = window.setInterval(refreshVisible, 61_000);
    window.addEventListener("focus", refreshVisible);
    document.addEventListener("visibilitychange", refreshVisible);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener("focus", refreshVisible);
      document.removeEventListener("visibilitychange", refreshVisible);
    };
  }, [watchQuota, panel, refresh]);

  return { quota, initializing, loading, failure, refresh };
}
