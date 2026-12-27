import { t } from "./locale";

export function ThinkingEffort() {
  const label = t("Thinking effort · Auto", "思考强度 · 自动");
  return <span className="builtin-effort" role="img" aria-label={label} title={label}>
    <svg viewBox="0 0 24 24" width="20" height="20" aria-hidden="true"
      fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round">
      <path d="M4.3 18.2a9.25 9.25 0 1 1 15.4 0" />
      <path d="M5.7 12.9h1M8 8l.7.8M12 6.6v1M16 8l-.7.8M18.3 12.9h-1" strokeWidth="1.45" />
      <path d="m12 14.2 2.6-4.4" strokeWidth="2.1" />
      <circle cx="12" cy="14.2" r="2" fill="currentColor" stroke="none" />
    </svg>
    {t("Auto", "自动")}
  </span>;
}
