import { useEffect, useRef, useState } from "react";
import { api } from "./api";
import { t } from "./locale";
import type { AudioExportFormat, VideoEditPlan, VideoExportProgress } from "./media-viewer-types";

type Format = "mp4" | AudioExportFormat;
type Run = { id?: string; cancelled: boolean; consuming: boolean; disposal?: Promise<void> };

async function dispose(run: Run) {
  const id = run.id;
  if (id) {
    run.disposal ??= api.viewerCancelVideoExport(id).then(() => {}, error => {
      run.disposal = undefined;
      throw error;
    });
    await run.disposal;
  }
}

/** One sequential poller for both local copies and sends. An export belongs
 * to this viewer instance and can be consumed only once, after completion. */
export function useVideoExport(source: string) {
  const current = useRef<Run | null>(null);
  const [active, setActive] = useState(false);
  const [progress, setProgress] = useState<VideoExportProgress>();
  const [format, setFormat] = useState<Format>("mp4");

  useEffect(() => () => {
    const run = current.current;
    if (run && !run.consuming) {
      run.cancelled = true;
      void dispose(run).catch(() => {});
    }
    current.current = null;
  }, [source]);

  async function cancel() {
    const run = current.current;
    if (!run || run.consuming || run.cancelled) return;
    run.cancelled = true;
    await dispose(run);
  }

  async function render<T>(plan: VideoEditPlan, kind: Format, consume: (id: string) => Promise<T>) {
    if (current.current) throw new Error(t("An export is already running.", "正在导出，请稍候。"));
    const run: Run = { cancelled: false, consuming: false };
    current.current = run;
    setActive(true);
    setFormat(kind);
    try {
      let status: VideoExportProgress | null = await api.viewerStartVideoExport(source, plan, kind);
      run.id = status.export_id;
      while (!run.cancelled && status?.status === "running") {
        setProgress(status);
        await new Promise(resolve => window.setTimeout(resolve, 220));
        if (!run.cancelled) status = await api.viewerVideoExportStatus(run.id);
      }
      if (run.cancelled || status?.status === "cancelled") return;
      if (status?.status !== "complete") throw new Error(status?.error || t("Could not export the edited media", "导出失败，请重试。"));
      setProgress(undefined);
      run.consuming = true;
      const result = await consume(run.id);
      run.id = undefined;
      return result;
    } finally {
      // Native save/send normally consume the job. This also covers a lost
      // status, a cancellation before start returned, or an interrupted dialog.
      await dispose(run).catch(() => {});
      if (current.current === run) {
        current.current = null;
        setProgress(undefined);
        setActive(false);
      }
    }
  }

  return { active, progress, format, cancel, render };
}
