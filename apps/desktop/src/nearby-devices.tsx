import { useContext, useEffect, useMemo, useState } from "react";
import { api, errorMessage } from "./api";
import type { Discovery, NearbyDevice } from "./api";
import { Dialog, People, displayName } from "./common";
import { ios, mobile, windows } from "./platform";
import { t } from "./locale";
import { currentDevice, deviceLabels, updateNearby } from "./nearby-selection";
import "./nearby-devices.css";

function DeviceSymbol() {
  return <svg aria-hidden="true" width="36" height="36" viewBox="0 0 36 36" fill="none"
    stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
    <path d="M17 24H7a3 3 0 0 1-3-3V10a3 3 0 0 1 3-3h17a3 3 0 0 1 3 3v1M15 24v4m-4 0h6" />
    <rect x="21" y="15" width="11" height="16" rx="2.6" />
    <path d="M25.5 28h2M10 14q4-3.8 8 0m-6 3q2-1.8 4 0" />
  </svg>;
}

function DiscoveryPlaceholder({ status }: { status: Discovery["status"] }) {
  const blocked = status !== "ready" && status !== "starting";
  return <div className="nearby-empty">
    <span className="nearby-signal" data-searching={!blocked}><DeviceSymbol /></span>
    <div role="status">
      {status === "starting" ? t("Finding devices…", "正在查找附近设备…")
        : status === "network_unavailable" ? (mobile ? t("Connect to Wi-Fi to find devices.", "连接 Wi-Fi 后可查找附近设备。")
          : t("No local network. Connect via Wi-Fi or Ethernet.", "未连接局域网，请检查 Wi-Fi 或网线。"))
        : status === "permission_denied" ? t("Allow Local Network access for Zibblu in iOS Settings.", "请在 iOS 设置中允许 Zibblu 访问本地网络。")
        : status === "discovery_failed" ? t("Can’t search this network. Retrying…", "暂时无法查找设备，正在重试…")
        : t("No nearby devices yet", "暂未发现附近设备")}
    </div>
  </div>;
}

function ConnectionHelp() {
  return <details className="nearby-help">
    <summary className="muted">{t("Connection help", "连接帮助")}</summary>
    <p className="muted">{t("Sign in to Zibblu on both devices on the same local network. ", "双方需在同一局域网登录 Zibblu。")}
      {ios ? t("Check Local Network access in iOS Settings and whether Wi-Fi allows devices to connect.", "检查 iOS 本地网络权限和 Wi-Fi 设备互通设置。")
        : windows ? t("Check whether Windows Firewall allows Zibblu on private networks.", "检查 Windows 防火墙是否允许 Zibblu 使用专用网络。")
        : t("Check whether the network allows devices to connect to one another.", "检查网络是否允许设备互通。")}</p>
  </details>;
}

export function NearbyDevices({ own, close, invited }: {
  own: string; close: () => void; invited: (id: string) => void;
}) {
  const { remarks } = useContext(People);
  const [discovery, setDiscovery] = useState<Discovery>({ status: "starting", devices: [] });
  const { devices, status } = discovery;
  const labels = useMemo(() => deviceLabels(devices), [devices]);
  // undefined = no selection yet, null = a selected identity disappeared.
  const [choice, setChoice] = useState<NearbyDevice | null>();
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState("");
  useEffect(() => {
    let disposed = false;
    let timer: number | undefined;
    async function refresh() {
      let next: Discovery;
      try { next = await api.nearbyDevices(); }
      catch { next = { status: "discovery_failed", devices: [] }; }
      if (disposed) return;
      setDiscovery(previous => updateNearby(previous, next));
      setChoice(previous => previous && !currentDevice(next, previous) ? null : previous);
      timer = window.setTimeout(refresh, 1000);
    }
    void refresh();
    return () => { disposed = true; window.clearTimeout(timer); };
  }, []);

  const selected = currentDevice(discovery, choice);
  const account = selected?.matched_account;
  async function invite() {
    if (!selected || account?.id === own || busy) return;
    setBusy(true);
    setFailure("");
    try { invited(await api.inviteNearby(selected.id, account?.id)); }
    catch (error) { setFailure(errorMessage(error)); setBusy(false); }
  }

  const title = t("Nearby devices", "附近设备");
  return <Dialog className="nearby-devices" title={title} close={close} closeDisabled={busy}>
    <p className="nearby-context">{devices.length
      ? t("Local network · Identities unverified", "同一局域网 · 身份未验证")
      : t("Private chat · Local network only", "私密聊天 · 仅限局域网")}</p>
    <div className="nearby-content">
      {devices.length ? <fieldset className="nearby-grid" disabled={busy}>
        <legend className="sr-only">{t("Private chat recipient", "私密聊天邀请对象")}</legend>
        {devices.map(device => {
          const match = device.matched_account;
          const name = match ? displayName(match, remarks) : t("Unknown", "未知设备");
          const id = labels.get(device.id);
          return <label className="nearby-tile" key={device.id} title={name + " · " + id}>
            <input type="radio" name="nearby-device" className="sr-only" checked={selected?.id === device.id}
              onChange={() => { setChoice(device); setFailure(""); }} />
            <span className="nearby-symbol"><DeviceSymbol /></span>
            <span className="nearby-name">{match && <span className="sr-only">{t("Possible match ", "可能是 ")}</span>}<bdi>{name}</bdi></span>
            <small dir="ltr">{id}</small>
          </label>;
        })}
      </fieldset> : <DiscoveryPlaceholder status={status} />}
      <div className="nearby-info">
        <div role="status">
          {selected && (account?.id === own
            ? t("You can’t invite your own account.", "不能邀请自己的账号。")
            : account ? <>{t("Possible match ", "可能是 ")}<bdi>@{account.handle}</bdi> · {t("Device", "设备")} <bdi>{labels.get(selected.id)}</bdi></>
            : t("The account will be verified before the invitation is sent.", "发送邀请前会先验证对方账号。"))}
          {choice === null && devices.length > 0 && t("Device or account changed. Select again.", "设备或账号已变动，请重新选择。")}
        </div>
        {failure && selected && <p className="inline-error" role="alert">{failure}</p>}
        {(status === "discovery_failed" || (status === "ready" && !devices.length) || (failure && selected)) && <ConnectionHelp />}
      </div>
    </div>
    <button type="button" className="button primary nearby-invite" disabled={busy || !selected || account?.id === own}
      onClick={() => void invite()}>{busy ? t("Connecting…", "正在连接…") : t("Invite to private chat", "邀请加入私密聊天")}</button>
  </Dialog>;
}
