import { useEffect, useState } from "react";

export const STATUS_DELAY_MS = 2000;

// Only defer the visual indicator. The action stays locked from the first click.
export function useDelayedStatus(pending: boolean, delayMs = STATUS_DELAY_MS) {
  const [visible, setVisible] = useState(false);
  useEffect(() => {
    if (!pending) {
      setVisible(false);
      return;
    }
    const timer = window.setTimeout(() => setVisible(true), delayMs);
    return () => window.clearTimeout(timer);
  }, [pending, delayMs]);
  return pending && visible;
}
