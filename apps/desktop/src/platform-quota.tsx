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
  return quota.used_percent >= 100 ? t("Weekly limit reached", "本周额度已用完") : t("Not enough quota available", "当前可用额度不足");
}

export function PlatformQuotaView({ quota }: { quota: PlatformQuota }) {
  const reset = new Intl.DateTimeFormat(t("en-US", "zh-CN"), {
    month:"numeric", day:"numeric", hour:"2-digit", minute:"2-digit", hourCycle:"h23", timeZone:"Asia/Shanghai",
  }).format(new Date(quota.reset_at));
  const label = t("Weekly usage", "本周额度已用");
  return <div className="platform-quota">
    <div><span>{label}</span><strong>{quota.used_percent}%</strong></div>
    <progress max={100} value={Math.min(100, quota.used_percent)} aria-label={label}/>
    <small>{t("Resets", "下次重置")} {reset} {t("Beijing time", "北京时间")}</small>
    {(quota.ai_allowed === false || quota.exhausted || quota.paused) && <span role="status">{limitMessage(quota)}</span>}
  </div>;
}
