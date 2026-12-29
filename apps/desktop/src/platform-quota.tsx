import type { PlatformQuota } from "./ai-api";
import { t } from "./locale";

export function modelLabel(item: PlatformQuota["models"][number], preferred: string | null) {
  return item.id === preferred ? item.name + t(" · Default", " · 默认") : item.name;
}

export function ModelCapabilities({ model }: { model?: PlatformQuota["models"][number] }) {
  if (!model) return null;
  const capabilities: Record<string, string> = {
    image: t("Images", "图片"), audio: t("Audio", "音频"),
    document: t("PDF", "文档"), web_search: t("Web search", "联网搜索"),
  };
  const labels = model.capabilities.map(capability => capabilities[capability]).filter(Boolean);
  return <small className="platform-features">{labels.length ? t("Also supports ", "支持") + labels.join(t(", ", "、")) : t("Text only", "仅支持文字")}</small>;
}

export function limitMessage(quota: PlatformQuota) {
  if (quota.ai_allowed === false) return t("Platform AI is not authorized for this account. Contact your administrator.", "此账户尚未获授权使用平台 AI，请联系管理员。");
  if (quota.paused) return t("AI is unavailable", "AI 暂不可用");
  if (quota.remaining_percent === 0) return quota.reservation_pending
    ? t("No shared quota available. Charges pending.", "共享额度暂时不足，部分待结算")
    : t("Shared weekly quota exhausted", "本周共享额度已用完");
  if (quota.product_remaining_percent === 0) return quota.product_reservation_pending
    ? t("No Zibblu quota available. Charges pending.", "Zibblu 额度暂时不足，部分待结算")
    : t("Zibblu weekly quota exhausted", "Zibblu 本周额度已用完");
  return t("Not enough quota available", "当前可用额度不足");
}

function RemainingQuota({ label, value }: { label: string; value?: number }) {
  // Legacy responses only have rounded usage. They cannot distinguish 99% from 100% remaining.
  const known = value != null && Number.isInteger(value) && value >= 0 && value <= 100;
  const text = known ? `${value}%` : t("Unknown", "未知");
  return <>
    <div><span>{label}</span><strong>{text}</strong></div>
    {known && <progress max={100} value={value} aria-label={label} aria-valuetext={text}/>}
  </>;
}

export function PlatformQuotaView({ quota }: { quota: PlatformQuota }) {
  const reset = new Intl.DateTimeFormat(t("en-US", "zh-CN"), {
    month:"numeric", day:"numeric", hour:"2-digit", minute:"2-digit", hourCycle:"h23", timeZone:"Asia/Shanghai",
  }).format(new Date(quota.reset_at));
  const pending = quota.reservation_pending || quota.product_reservation_pending;
  return <div className="platform-quota">
    <RemainingQuota label={t("Shared weekly quota remaining", "共享周额度剩余")} value={quota.remaining_percent}/>
    {(quota.product_remaining_percent != null || quota.product_percent != null) &&
      <RemainingQuota label={t("Zibblu weekly quota remaining", "Zibblu 周额度剩余")} value={quota.product_remaining_percent}/>}
    {pending && !quota.exhausted && <small>{t("Remaining quota excludes pending charges.", "剩余额度已扣除待结算部分。")}</small>}
    <small>{t("Resets", "下次重置")} {reset} {t("Beijing time", "北京时间")}</small>
    {(quota.ai_allowed === false || quota.exhausted || quota.paused) && <span role="status">{limitMessage(quota)}</span>}
  </div>;
}
