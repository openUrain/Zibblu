import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { ai, hasCatalog, type PlatformQuota } from "./ai-api";
import { noticeAccepted } from "./ai-terms";
import { windows } from "./platform";
import { errorMessage } from "./api";
import { appLanguage } from "./locale";

// A single native session cache serves the assistant and the separate Settings webview.
// The renderer only holds the current view, never a previous login's quota.
export function useModelCatalog(server: string, owner: string) {
  const language = appLanguage();
  const [quota, setQuota] = useState<PlatformQuota>();
  const [initializing, setInitializing] = useState(hasCatalog(server));
  const [loading, setLoading] = useState(false);
  const [failure, setFailure] = useState("");
  const order = useRef(0);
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
    setFailure("");
    if (force) setLoading(true);
    try {
      // Windows checks the installation receipt in the native catalog command.
      if ((!windows && !await noticeAccepted(language)) || ticket !== order.current) return;
      const live = await ai.quota(owner, force);
      if (ticket === order.current) setQuota(live);
    } catch (error) {
      if (ticket === order.current) setFailure(errorMessage(error));
    } finally {
      if (ticket === order.current) {
        setInitializing(false);
        setLoading(false);
      }
    }
  }, [official, owner, language]);

  useEffect(() => {
    if (!official) return;
    const label = getCurrentWindow().label;
    const stop = listen<string>("zibblu-ai-catalog-changed", event => {
      if (event.payload !== label) void refresh();
    });
    const ready = listen("zibblu-ai-notice-ready", () => void refresh());
    setLoading(true);
    void refresh();
    return () => {
      order.current++;
      void stop.then(unlisten => unlisten());
      void ready.then(unlisten => unlisten());
    };
  }, [official, refresh]);

  return { quota, initializing, loading, failure, refresh };
}
