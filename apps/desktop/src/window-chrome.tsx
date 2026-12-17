import { Minus, MaximizeWindow, RestoreWindow, X } from "./icons";
import { useEffect, useState } from "react";
import type { ReactNode } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { errorMessage } from "./api";
import type { CloseAction } from "./api";
import { Dialog, SegmentedControl } from "./common";
import { WindowScene } from "./settings-scenes";

import { actions, t } from "./locale";
import { windows } from "./platform";

export { windows } from "./platform";
const appWindow = getCurrentWindow();

export function WindowDrag({ className = "", children }: { className?: string; children?: ReactNode }) {
  return <div className={`window-drag ${className}`} data-tauri-drag-region={windows ? "" : undefined}
    onPointerDown={event => {
      if (!windows || event.pointerType !== "mouse" || event.button !== 0 || event.target !== event.currentTarget) return;
      const field = document.activeElement;
      // Tauri cancels the default mousedown behavior when starting a native window drag.
      if ((field instanceof HTMLInputElement || field instanceof HTMLTextAreaElement)
          && field.parentElement?.matches(".floating-field")) field.blur();
    }}>{children}</div>;
}

export function WindowControls({ compact = false }: { compact?: boolean }) {
  const [maximized, setMaximized] = useState(false);
  const [failure, setFailure] = useState("");

  useEffect(() => {
    if (compact) return;
    const update = () => void appWindow.isMaximized().then(setMaximized).catch(() => {});
    const resized = appWindow.onResized(update);
    update();
    return () => { void resized.then(unlisten => unlisten()); };
  }, [compact]);

  function run(action: () => Promise<void>) {
    setFailure("");
    void action().catch(error => setFailure(errorMessage(error)));
  }

  const maximizeLabel = maximized ? t("Restore window", "还原窗口") : t("Maximize window", "最大化窗口");
  return <div className="window-controls" role="group" aria-label={t("Window controls", "窗口控制")}>
    <button type="button" aria-label={t("Minimize window", "最小化窗口")} title={t("Minimize window", "最小化窗口")} onClick={() => run(() => appWindow.minimize())}><Minus size={16} /></button>
    {!compact && <button type="button" aria-label={maximizeLabel} title={maximizeLabel} onClick={() => run(() => appWindow.toggleMaximize())}>
      {maximized ? <RestoreWindow size={16} /> : <MaximizeWindow size={16} />}
    </button>}
    <button type="button" className="window-close" aria-label={t("Close window", "关闭窗口")} title={t("Close window", "关闭窗口")} onClick={() => run(() => appWindow.close())}><X size={17} /></button>
    {failure && <p className="window-error inline-error" role="alert">{failure}</p>}
  </div>;
}

export function CloseActionChoices({ action, choose, disabled, showDefault }: {
  action?: CloseAction; choose: (action: CloseAction) => void; disabled?: boolean; showDefault?: boolean;
}) {
  const title = t("When closing the main window", "关闭主窗口时");
  const [preview, setPreview] = useState<CloseAction>();
  const option = (value: CloseAction, label: string) => ({
    value, label,
    icon: <span className="close-preview" data-animate={value === preview || undefined}>
      <WindowScene mode={value} />
    </span>,
  });
  return <div className="close-action-options">
    <div className="close-action-label">{title}
      {showDefault && !action && <small>{t("Ask before closing", "关闭时询问")}</small>}
    </div>
    <SegmentedControl label={title} value={action} disabled={disabled}
      onChange={next => { setPreview(next); choose(next); }}
      options={[
        option("exit", t("Exit Zibblu", "退出 Zibblu")),
        option("tray", t("Minimize to tray", "最小化到托盘")),
      ]} />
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

  return open && <Dialog title={t("Close Zibblu", "关闭 Zibblu")} className="close-action-dialog" close={cancel} closeDisabled={busy}>
    <CloseActionChoices action={action} choose={setAction} disabled={busy} />
    {failure && <p className="inline-error" role="alert">{failure}</p>}
    <div className="dialog-actions">
      <button className="button subtle" onClick={cancel} disabled={busy}>{actions.cancel}</button>
      <button className="button primary" onClick={() => void confirm()} disabled={busy || !action}>{t("Confirm", "确定")}</button>
    </div>
  </Dialog>;
}
