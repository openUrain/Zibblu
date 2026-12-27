import { useCallback, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api, errorMessage } from "./api";
import type { CloseAction, Preferences, SettingsData } from "./api";
import { AssistantSettings, useAssistantDirectory } from "./ai";
import { People } from "./common";
import { actions, appLanguage, t } from "./locale";
import { SettingsView } from "./workspace";
import { useDelayedStatus } from "./use-delayed-status";
import { UtilityBar } from "./login-servers";
import { StorageSettings } from "./storage-settings";
import { ImageCache } from "./workspace-cache";
import { WorkspaceImages } from "./workspace-image";

// No second sync loop or chat workspace. The main window remains responsible for delivery.
export function SettingsWindow() {
  const [state, setState] = useState<SettingsData>();
  const [prefs, setPrefs] = useState<Preferences>();
  const [failure, setFailure] = useState("");
  const [attempt, setAttempt] = useState(0);
  const aiDirectory = useAssistantDirectory();
  const [revision, setRevision] = useState(0);
  const [cache] = useState(() => new ImageCache());
  const [notice, setNotice] = useState<{ text: string }>();
  const notify = useCallback((text: string) => setNotice({ text }), []);

  useEffect(() => {
    if (!notice) return;
    const timer = window.setTimeout(() => setNotice(undefined), 2300);
    return () => window.clearTimeout(timer);
  }, [notice]);

  useEffect(() => {
    let current = true;
    setFailure("");
    void Promise.all([api.settingsData(), api.preferences()]).then(([data, preferences]) => {
      if (!current) return;
      setState(data);
      setPrefs(preferences);
    }).catch(error => { if (current) setFailure(errorMessage(error)); });
    const close = listen<CloseAction>("zibblu-close-action", ({ payload }) =>
      setPrefs(previous => previous && { ...previous, close_action: payload }));
    const storage = listen("zibblu-chat-changed", () => setRevision(n => n + 1));
    return () => {
      current = false;
      cache.retain(() => false);
      for (const task of [storage, close]) void task.then(stop => stop());
    };
  }, [attempt, cache]);

  // Returning from the main window can follow a profile edit. Reuse its
  // filtered settings snapshot without replacing preferences being edited here.
  const owner = state?.user.id;
  const server = state?.server;
  useEffect(() => {
    if (!owner || !server) return;
    let sequence = 0;
    const refreshIdentity = async () => {
      const request = ++sequence;
      try {
        const latest = await api.settingsData();
        if (request !== sequence) return;
        if (latest.user.id !== owner || latest.server !== server) {
          setState(undefined);
          setFailure(t("Your sign-in changed. Reopen Settings.", "登录状态已变化，请重新打开设置。"));
          return;
        }
        setState(previous => previous && {
          ...previous, own_cover: latest.own_cover,
          directory: { ...previous.directory, avatars: latest.directory.avatars, names: latest.directory.names },
        });
      } catch (error) {
        if (request !== sequence) return;
        // A missing picture is optional. A rejected snapshot cannot confirm
        // that the person who opened this window is still signed in.
        setState(undefined);
        setFailure(errorMessage(error));
      }
    };
    window.addEventListener("focus", refreshIdentity);
    return () => { ++sequence; window.removeEventListener("focus", refreshIdentity); };
  }, [owner, server]);

  const directory = state?.directory;
  useEffect(() => {
    cache.retain(key => {
      const [kind, id, version] = key.split("/");
      if (kind === "cover") return id === owner && version === state?.own_cover?.version;
      if (kind === "avatar") return version === directory?.avatars[id];
      return true;
    });
  }, [cache, directory?.avatars, owner, state?.own_cover]);
  const showLoading = useDelayedStatus(!failure && (!prefs || !directory));
  const remarks = { ...directory?.names, ...directory?.remarks };
  return <main className="utility-shell settings-window" onKeyDown={event => {
    if (event.key !== "Escape" || event.defaultPrevented || event.nativeEvent.isComposing
      || document.querySelector("dialog[open], [role=menu], [role=listbox]")) return;
    void getCurrentWindow().close();
  }}>
    <UtilityBar />
    <div className="utility-pane">
      {failure ? <div className="settings-feedback">
        <p role="alert" className="inline-error">{failure}</p>
        <button className="button subtle" onClick={() => setAttempt(n => n + 1)}>{actions.retry}</button>
      </div> : state && prefs && directory ?
        <People.Provider value={{ remarks, avatars: directory.avatars, online: true }}>
          <WorkspaceImages.Provider value={{ cache, avatarExpires: Infinity, previewAccess: () => undefined }}>
            <SettingsView standalone session={state} cover={state.own_cover} notify={notify} openAssistants={state.assistants}
              language={appLanguage()} setLanguage={api.setAppLanguage}
              privateQuiet={prefs.private_quiet} setPrivateQuiet={async value => {
                await api.setPrivateQuiet(value);
                setPrefs(previous => previous && { ...previous, private_quiet: value });
              }}
              closeAction={prefs.close_action} setCloseAction={api.setCloseAction}
              readReceipts={directory.read_receipts} setReadReceipts={async enabled => {
                await api.setReadReceipts(enabled);
                setState(previous => previous && { ...previous, directory: { ...previous.directory, read_receipts: enabled } });
              }}
              storageSettings={<StorageSettings ownId={state.user.id} conversations={directory.conversations}
                remarks={remarks} avatars={directory.avatars} revision={revision}
                loadStats={api.storageStats} clearCache={api.clearCache} clearAiPromptItems={api.clearAiPromptItems} />}
              assistantSettings={<AssistantSettings owner={state.user.id} server={state.server} {...aiDirectory} onNotice={notify} />} />
          </WorkspaceImages.Provider>
        </People.Provider> : showLoading && <p role="status" className="muted">{t("Loading settings…", "正在载入设置…")}</p>}
    </div>
    {notice && <div className="settings-notice" role="status">{notice.text}</div>}
  </main>;
}
