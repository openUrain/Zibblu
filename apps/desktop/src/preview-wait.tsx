import { useState } from "react";
import { LoaderCircle } from "./icons";
import { useDelayedStatus } from "./use-delayed-status";

export const PREVIEW_WAIT_MS = 350;

/** Shared by chat, thumbnail tiles and viewers. A cold window and its first
 * decoded frame share one deadline, including when motion is reduced. */
export function PreviewWait({ label, since, overlay = false }: {
  label: string;
  since?: number;
  overlay?: boolean;
}) {
  const [delay] = useState(() => since === undefined
    ? PREVIEW_WAIT_MS : Math.max(0, PREVIEW_WAIT_MS - (performance.now() - since)));
  const visible = useDelayedStatus(true, delay);
  if (!visible && delay > 0) return null;
  return <span className="preview-wait" data-overlay={overlay || undefined} role="status" aria-label={label}>
    <LoaderCircle className="preview-spinner" size={16} aria-hidden />
  </span>;
}
