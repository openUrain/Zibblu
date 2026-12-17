import { createContext } from "react";

export type AppLanguage = "zh-CN" | "en";

let language: AppLanguage = globalThis.navigator?.language.toLowerCase().startsWith("zh") ? "zh-CN" : "en";

export const LanguageContext = createContext<AppLanguage>(language);

export function forwardNotice({ sent, queued }: { sent: number; queued: number }) {
  if (sent && queued) return t(`Sent to ${sent} · ${queued} pending`, `已发送到 ${sent} 个会话，${queued} 个待发送`);
  if (queued) return t(`Pending for ${queued} chat${queued === 1 ? "" : "s"}`, `待发送至 ${queued} 个会话`);
  return sent ? t(`Sent to ${sent} chat${sent === 1 ? "" : "s"}`, `已发送到 ${sent} 个会话`) : "";
}

export function appLanguage() {
  return language;
}

export function applyAppLanguage(preference?: AppLanguage) {
  if (preference) language = preference;
  if (typeof document !== "undefined") document.documentElement.lang = language;
}

export function t(english: string, simplifiedChinese: string) {
  return language === "zh-CN" ? simplifiedChinese : english;
}

// The native language-change event can arrive after the save call resolves.
export function savedLabel(forLanguage: AppLanguage) {
  return forLanguage === "zh-CN" ? "已保存" : "Saved";
}

export const actions = {
  get back() { return t("Back", "返回"); },
  get cancel() { return t("Cancel", "取消"); },
  get save() { return t("Save", "保存"); },
  get saving() { return t("Saving…", "保存中…"); },
  get saved() { return savedLabel(language); },
  get retry() { return t("Retry", "重试"); },
};
