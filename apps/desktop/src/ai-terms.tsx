import { useCallback, useEffect, useState } from "react";
import { ai } from "./ai-api";
import type { AiTerms } from "./ai-api";
import { errorMessage } from "./api";
import { Dialog } from "./common";
import { appLanguage, t } from "./locale";

export const aiTermsLabel = () => t("AI terms and privacy", "AI 条款与隐私说明");

let recording: Promise<void> | undefined;

export function useAiTerms() {
  const language = appLanguage();
  return useCallback(async () => {
    await recording;
    if (!(await ai.terms(language)).accepted) {
      throw new Error(t("Open the main Zibblu window to see the current data notice before using AI.", "请先在 Zibblu 主窗口查看本版数据说明。"));
    }
  }, [language]);
}

// Mount only in the main window. Starting in the background, restoring a
// session, reading the notice, and synthetic DOM events do not count as use.
export function AiUseNotice() {
  const language = appLanguage();
  const [notice, setNotice] = useState<AiTerms>();
  const [failure, setFailure] = useState("");
  const [reading, setReading] = useState(false);
  const [retry, setRetry] = useState(0);
  useEffect(() => {
    let active = true;
    setNotice(undefined);
    setFailure("");
    void ai.terms(language).then(next => { if (active && !next.accepted) setNotice(next); })
      .catch(error => { if (active) setFailure(errorMessage(error)); });
    return () => { active = false; };
  }, [language, retry]);
  useEffect(() => {
    if (!notice || reading || failure) return;
    const record = (event: Event) => {
      if (recording || !event.isTrusted || document.hidden || !(event.target instanceof Element)) return;
      if (event.target.closest(".ai-use-notice, .ai-terms-dialog, .window-controls, [data-tauri-drag-region]")) return;
      if (!event.target.closest("button, a[href], [role=button], [role=tab], textarea, input, [contenteditable=true]")) return;
      recording = ai.recordUse(notice.text).then(() => setNotice(undefined))
        .catch(error => setFailure(errorMessage(error))).finally(() => { recording = undefined; });
    };
    document.addEventListener("click", record, true);
    document.addEventListener("input", record, true);
    return () => {
      document.removeEventListener("click", record, true);
      document.removeEventListener("input", record, true);
    };
  }, [notice, reading, failure]);

  if (!notice && !failure) return null;
  return <aside className="ai-use-notice" aria-live="polite">
    {failure ? <>
      <span role="alert">{failure}</span>
      <button type="button" className="text-button" onClick={() => setRetry(value => value + 1)}>{t("Retry", "重试")}</button>
    </> : <>
      <span>{t("By using Zibblu, you agree to its AI terms. When asked, AI can search across authorized ordinary chats and read files, contacts and groups. Revoke in Settings.",
        "使用 Zibblu 即同意 AI 条款。仅在你提问时，AI 可跨会话检索已授权的普通聊天，按需读取附件、联系人和群资料。可在设置中撤销。")}</span>
      <button type="button" className="text-button" onClick={() => setReading(true)}>{t("Read terms", "查看全文")}</button>
    </>}
    {reading && <AiTermsDialog close={() => setReading(false)} />}
  </aside>;
}

export function AiTermsDialog({ close }: { close: () => void }) {
  const language = appLanguage();
  const [terms, setTerms] = useState<AiTerms>();
  const [failure, setFailure] = useState("");
  useEffect(() => {
    let active = true;
    void ai.terms(language).then(value => { if (active) setTerms(value); })
      .catch(error => { if (active) setFailure(errorMessage(error)); });
    return () => { active = false; };
  }, [language]);

  return <Dialog title={aiTermsLabel()} className="ai-terms-dialog" close={close}>
    {terms ? <>
      <div className="ai-terms-text" tabIndex={0} role="region" aria-label={aiTermsLabel()}>
        {terms.text.trim().split(/\r?\n\r?\n/).map((paragraph, index) => <p key={index}>{paragraph}</p>)}
      </div>
      <div className="dialog-actions">
        <button className="button subtle" type="button" onClick={close}>{t("Close", "关闭")}</button>
      </div>
    </> : !failure && <p role="status">{t("Loading terms…", "条款加载中…")}</p>}
    {failure && <p className="inline-error" role="alert">{failure}</p>}
  </Dialog>;
}
