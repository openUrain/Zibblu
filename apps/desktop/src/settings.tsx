import { Bot, CircleUserRound, Monitor, RefreshCw, SlidersHorizontal } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import type { ReactNode } from "react";
import { api, errorMessage } from "./api";
import type { CloseAction, Device, Session } from "./api";
import { dateTimeLabel } from "./common";
import { CloseActionChoices, windows } from "./window-chrome";

type SettingsSection = "account" | "general" | "ai";

const sections = [
  { id: "account", label: "Account & Devices", Icon: CircleUserRound },
  { id: "general", label: "General & Privacy", Icon: SlidersHorizontal },
  { id: "ai", label: "AI Assistants", Icon: Bot },
] as const;

export function SettingsView({ session, privateQuiet, setPrivateQuiet, readReceipts, setReadReceipts, closeAction, setCloseAction, assistantSettings }: {
  session: Session;
  closeAction?: CloseAction; setCloseAction: (action: CloseAction) => Promise<void>;
  privateQuiet: boolean; setPrivateQuiet: (quiet: boolean) => Promise<void>;
  readReceipts: boolean; setReadReceipts: (enabled: boolean) => Promise<void>;
  assistantSettings: ReactNode;
}) {
  const [section, setSection] = useState<SettingsSection>("account");
  const [failure, setFailure] = useState("");
  const [saving, setSaving] = useState(false);
  const [devices, setDevices] = useState<Device[]>();
  const [loadingDevices, setLoadingDevices] = useState(false);
  const [retiring, setRetiring] = useState<Device>();

  const loadDevices = useCallback(async () => {
    setLoadingDevices(true);
    setFailure("");
    try { setDevices(await api.devices()); }
    catch (error) { setFailure(errorMessage(error)); }
    finally { setLoadingDevices(false); }
  }, []);

  useEffect(() => {
    if (section === "account" && devices === undefined) void loadDevices();
  }, [section, devices, loadDevices]);

  async function save(change: () => Promise<void>) {
    setSaving(true);
    setFailure("");
    try { await change(); }
    catch (error) { setFailure(errorMessage(error)); }
    finally { setSaving(false); }
  }

  return <div className="settings-split">
    <aside className="settings-nav" aria-label="Settings categories">
      <h1>Settings</h1>
      <div className="settings-nav-list">
        {sections.map(({ id, label, Icon }) => <button key={id} type="button"
          className={"settings-nav-item" + (section === id ? " active" : "")}
          aria-current={section === id ? "page" : undefined}
          onClick={() => { setSection(id); setFailure(""); }}>
          <Icon size={17} /><span>{label}</span>
        </button>)}
      </div>
    </aside>

    <section className="settings-detail">
      {section === "account" && <div className="settings-panel">
        <div className="settings-group">
          <h2>Account</h2>
          <div className="settings-row">
            <div><strong>@{session.user.handle}</strong><small className="server-address">{session.server}</small></div>
          </div>
        </div>
        <div className="settings-group">
          <div className="settings-group-head">
            <h2>Active devices</h2>
            <button className="icon-button compact-btn" type="button" aria-label="Refresh devices" title="Refresh devices"
              disabled={loadingDevices || saving} onClick={() => void loadDevices()}><RefreshCw size={15} /></button>
          </div>
          {loadingDevices && !devices && <p className="muted" role="status">Loading devices…</p>}
          {devices && <div className="device-list">
            {devices.map(device => <div className="device-row" key={device.id}>
              <Monitor size={17} className="muted" aria-hidden="true" />
              <div className="device-info">
                <strong>{device.current ? "This device" : "Device " + device.id.slice(0, 8)}</strong>
                <small>Last active {dateTimeLabel(device.last_seen_at)}</small>
              </div>
              {device.current ? <span className="status-tag">Current</span>
                : retiring?.id === device.id ? <div className="device-confirm">
                  <button className="button subtle small" type="button" disabled={saving} onClick={() => setRetiring(undefined)}>Cancel</button>
                  <button className="button danger small" type="button" disabled={saving} onClick={() => void save(async () => {
                    await api.retireDevice(device.id);
                    setDevices(current => current?.filter(item => item.id !== device.id));
                    setRetiring(undefined);
                  })}>Confirm retire</button>
                </div>
                : <button className="text-button danger" type="button" disabled={saving} onClick={() => setRetiring(device)}>Retire</button>}
            </div>)}
          </div>}
        </div>
        {failure && <p className="inline-error" role="alert">{failure}</p>}
      </div>}

      {section === "general" && <div className="settings-panel">
        <div className="settings-group">
          <h2>General & Privacy</h2>
          {windows && <div className="settings-row">
            <CloseActionChoices action={closeAction} choose={action => void save(() => setCloseAction(action))} disabled={saving} />
          </div>}
          <label className="setting-switch">
            <span><strong>Read receipts</strong><small>Shared in direct chats only when both accounts enable this.</small></span>
            <input type="checkbox" role="switch" checked={readReceipts} disabled={saving}
              onChange={event => { const enabled = event.target.checked; void save(() => setReadReceipts(enabled)); }} />
            <span className="switch-track" aria-hidden="true" />
          </label>
          <label className="setting-switch">
            <span><strong>Pause private invitation pop-ups</strong><small>Pending invitations remain accessible in Private chats.</small></span>
            <input type="checkbox" role="switch" checked={privateQuiet} disabled={saving}
              onChange={event => { const quiet = event.target.checked; void save(() => setPrivateQuiet(quiet)); }} />
            <span className="switch-track" aria-hidden="true" />
          </label>
        </div>
        {failure && <p className="inline-error" role="alert">{failure}</p>}
      </div>}

      {section === "ai" && <div className="settings-panel">
        {assistantSettings}
      </div>}
    </section>
  </div>;
}
