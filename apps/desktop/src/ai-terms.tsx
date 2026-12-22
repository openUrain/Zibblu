import { useEffect, useState } from "react";
import { ai } from "./ai-api";
import type { AiTerms } from "./ai-api";
import { errorMessage } from "./api";
import { Dialog } from "./common";
import { actions, appLanguage, t } from "./locale";

export const aiTermsLabel = () => t("AI terms and privacy", "AI 条款与隐私说明");

export function useAiTerms(onDecline?: () => void) {
  const [reviewing, setReviewing] = useState<{ showModels?: () => void }>();
  return {
    async requireAcceptance(isCurrent?: () => boolean, showModels?: () => void) {
      const { accepted } = await ai.terms(appLanguage());
      if (isCurrent && !isCurrent()) return false;
      if (accepted) return true;
      setReviewing({ showModels });
      return false;
    },
    review: () => setReviewing({}),
    dialog: reviewing ? <AiTermsDialog close={() => setReviewing(undefined)} showModels={reviewing.showModels} onDecline={onDecline} /> : null,
  };
}

export function AiTermsDialog({ close, onDecline, showModels }: { close: () => void; onDecline?: () => void; showModels?: () => void }) {
  const language = appLanguage();
  const [terms, setTerms] = useState<AiTerms>();
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState("");
  useEffect(() => {
    let active = true;
    void ai.terms(language).then(value => { if (active) setTerms(value); })
      .catch(error => { if (active) setFailure(errorMessage(error)); });
    return () => { active = false; };
  }, [language]);

  async function accept() {
    if (!terms || terms.accepted || busy) return;
    setBusy(true);
    setFailure("");
    try {
      await ai.acceptTerms(terms.text);
      close();
      // Only resume a read of the catalog. Sending and saving need their own action.
      showModels?.();
    }
    catch (error) { setFailure(errorMessage(error)); }
    finally { setBusy(false); }
  }

  function dismiss() {
    if (!terms?.accepted) onDecline?.();
    close();
  }

  return <Dialog title={aiTermsLabel()} className="ai-terms-dialog" close={dismiss} closeDisabled={busy}>
    {terms ? <>
      <div className="ai-terms-text" tabIndex={0} role="region" aria-label={aiTermsLabel()}>
        {terms.text.trim().split(/\r?\n\r?\n/).map((paragraph, index) => <p key={index}>{paragraph}</p>)}
      </div>
      <div className="dialog-actions">
        <button className="button subtle" type="button" disabled={busy} onClick={dismiss}>
          {terms.accepted ? t("Close", "关闭") : actions.cancel}
        </button>
        {!terms.accepted && <button className="button primary" type="button" disabled={busy} onClick={() => void accept()}>
          {t("Accept terms", "接受条款")}
        </button>}
      </div>
    </> : !failure && <p role="status">{t("Loading terms…", "条款加载中…")}</p>}
    {failure && <p className="inline-error" role="alert">{failure}</p>}
  </Dialog>;
}
