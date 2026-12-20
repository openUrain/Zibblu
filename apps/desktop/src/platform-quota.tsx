import type { PlatformQuota } from "./ai-api";
import { t } from "./locale";

export function modelLabel(item: PlatformQuota["models"][number], preferred: string | null) {
  return item.id === preferred ? item.name + t(" · Default", " · 默认") : item.name;
}

export function ModelCapabilities({ model }: { model?: PlatformQuota["models"][number] }) {
  if (!model) return null;
  const capabilities: Record<string, string> = {
    image: t("Images", "图片"), audio: t("Audio", "音频"),
    document: t("PDF", "文档"), tools: t("Retrieval", "检索"),
  };
  const labels = model.capabilities.map(capability => capabilities[capability]).filter(Boolean);
  return <small className="platform-features">{[t("Text", "文本"), ...labels].join(" · ")}</small>;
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
    {quota.product_percent != null && <small>{t("Zibblu usage", "Zibblu 子额度已用")} {quota.product_percent}%</small>}
    {quota.reserved_percent > 0 && <small>{t("Reserved", "预留中")} {quota.reserved_percent}%</small>}
    {(quota.exhausted || quota.paused) && <span role="status">{quota.paused
      ? t("AI is paused.", "AI 服务已暂停。") : t("Weekly limit reached.", "本周额度已用完。")}</span>}
  </div>;
}
