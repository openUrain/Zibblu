import { Minus, Square, Copy, X } from "lucide-react";
import { useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { errorMessage } from "./api";
import type { CloseAction } from "./api";
import { Dialog, SegmentedControl } from "./common";

export const windows = navigator.userAgent.includes("Windows");
const appWindow = getCurrentWindow();

export function WindowControls() {
  const [maximized, setMaximized] = useState(false);
  const [failure, setFailure] = useState("");

  useEffect(() => {
    const update = () => void appWindow.isMaximized().then(setMaximized).catch(() => {});
    const resized = appWindow.onResized(update);
    update();
    return () => { void resized.then(unlisten => unlisten()); };
  }, []);

  function run(action: () => Promise<void>) {
    setFailure("");
    void action().catch(error => setFailure(errorMessage(error)));
  }

  const maximizeLabel = maximized ? "Restore window" : "Maximize window";
  return <div className="window-controls" role="group" aria-label="Window controls">
    <button type="button" aria-label="Minimize window" title="Minimize window" onClick={() => run(() => appWindow.minimize())}><Minus size={16} /></button>
    <button type="button" aria-label={maximizeLabel} title={maximizeLabel} onClick={() => run(() => appWindow.toggleMaximize())}>
      {maximized ? <Copy size={14} /> : <Square size={13} />}
    </button>
    <button type="button" className="window-close" aria-label="Close window" title="Close window" onClick={() => run(() => appWindow.close())}><X size={17} /></button>
    {failure && <p className="window-error inline-error" role="alert">{failure}</p>}
  </div>;
}

export function CloseActionChoices({ action, choose, disabled }: {
  action?: CloseAction; choose: (action: CloseAction) => void; disabled?: boolean;
}) {
  return <div className="close-action-options">
    <span className="setting-label">When closing the window</span>
    <SegmentedControl
      label="When closing the window"
      value={action}
      disabled={disabled}
      onChange={choose}
      options={[
        { value: "exit", label: "Exit Zibblu" },
        { value: "tray", label: "Minimize to tray" },
      ]}
    />
  </div>;
}

export function WindowClosePrompt({ save }: { save: (action: CloseAction) => Promise<void> }) {
  const [open, setOpen] = useState(false);
  const [action, setAction] = useState<CloseAction>();
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState("");

  useEffect(() => {
    const requested = getCurrentWindow().listen("choose-close-action", () => setOpen(true));
    return () => { void requested.then(unlisten => unlisten()); };
  }, []);

  function cancel() {
    setOpen(false);
    setAction(undefined);
    setFailure("");
  }

  async function confirm() {
    if (!action || busy) return;
    setBusy(true);
    setFailure("");
    try {
      await save(action);
      await getCurrentWindow().close();
      cancel();
    } catch (error) { setFailure(errorMessage(error)); }
    finally { setBusy(false); }
  }

  return open && <Dialog title="Close Zibblu" close={cancel} closeDisabled={busy}>
    <CloseActionChoices action={action} choose={setAction} disabled={busy} />
    {failure && <p className="inline-error" role="alert">{failure}</p>}
    <div className="dialog-actions">
      <button className="button subtle" onClick={cancel} disabled={busy}>Cancel</button>
      <button className="button primary" onClick={() => void confirm()} disabled={busy || !action}>Confirm</button>
    </div>
  </Dialog>;
}
