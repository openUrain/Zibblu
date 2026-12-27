use crate::commands::{AppLanguage, Desktop, Result as CommandResult};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{fs, path::Path};
#[cfg(not(windows))]
use std::io::Write;
use tauri::State;

#[cfg(any(not(target_os = "ios"), test))]
const ENGLISH_TERMS: &str = include_str!("../windows-ai-terms.en.txt");
#[cfg(any(not(target_os = "ios"), test))]
const CHINESE_TERMS: &str = include_str!("../windows-ai-terms.zh-CN.txt");
#[cfg(any(target_os = "ios", test))]
const IOS_ENGLISH_TERMS: &str = include_str!("../ios-ai-terms.en.txt");
#[cfg(any(target_os = "ios", test))]
const IOS_CHINESE_TERMS: &str = include_str!("../ios-ai-terms.zh-CN.txt");
const ACCEPTED_FILE: &str = "accepted-ai-terms.txt";

fn terms() -> (&'static str, &'static str) {
    #[cfg(windows)]
    return (ENGLISH_TERMS, CHINESE_TERMS);
    #[cfg(target_os = "ios")]
    return (IOS_ENGLISH_TERMS, IOS_CHINESE_TERMS);
    #[cfg(not(any(windows, target_os = "ios")))]
    {
        static TERMS: std::sync::LazyLock<(String, String)> = std::sync::LazyLock::new(|| (
            ENGLISH_TERMS.replace("Windows ", "").replace("Version 10", "Version 9")
                .replace("By installing Zibblu you agree to these terms. Setup records this version on this device when installation completes.",
                         "By using Zibblu you agree to these terms. This device records the current version on first use."),
            CHINESE_TERMS.replace("Windows ", "").replace("第 10 版", "第 9 版")
                .replace("安装 Zibblu 即表示同意本说明。安装完成后，安装程序会在本机记录这一版本。",
                         "使用 Zibblu 即表示同意本说明。首次使用后，本机会记录这一版本。"),
        ));
        (&TERMS.0, &TERMS.1)
    }
}

#[derive(Serialize)]
pub(crate) struct AiTerms {
    text: &'static str,
    accepted: bool,
}

fn matches_terms(accepted: &str, english: &str, chinese: &str) -> bool {
    accepted.lines().eq(english.lines()) || accepted.lines().eq(chinese.lines())
}

fn is_accepted(data: &Path) -> Result<bool> {
    let (english, chinese) = terms();
    match fs::read_to_string(data.join(ACCEPTED_FILE)) {
        Ok(accepted) => Ok(matches_terms(&accepted, english, chinese)),
        Err(error) if matches!(error.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::InvalidData) => Ok(false),
        Err(error) => Err(error).context("Could not read AI terms acceptance"),
    }
}

pub(crate) fn require_accepted(data: &Path) -> Result<()> {
    #[cfg(windows)]
    ensure!(is_accepted(data)?, "Run the current Windows installer interactively to enable AI.");
    #[cfg(not(windows))]
    ensure!(is_accepted(data)?, "Open the main Zibblu window to see the current data notice before using AI.");
    Ok(())
}

pub(crate) async fn after_acceptance<T, E>(
    data: &Path,
    request: impl std::future::Future<Output = std::result::Result<T, E>>,
) -> std::result::Result<T, E>
where
    E: From<anyhow::Error>,
{
    require_accepted(data)?;
    request.await
}

#[tauri::command]
pub(crate) fn ai_terms(state: State<'_, Desktop>, language: Option<AppLanguage>) -> CommandResult<AiTerms> {
    let (english, chinese) = terms();
    let language = state.app_language().or(language).unwrap_or_default();
    Ok(AiTerms {
        text: language.text(english, chinese).trim_start_matches('\u{feff}'),
        accepted: is_accepted(state.data_dir())?,
    })
}

#[cfg(not(windows))]
#[tauri::command]
pub(crate) fn ai_record_use(
    window: tauri::WebviewWindow, state: State<'_, Desktop>, text: String,
) -> CommandResult<()> {
    use tauri::Emitter;
    record_use(state.data_dir(), window.label(), &text).context("Could not record AI terms acceptance")?;
    let _ = window.emit("zibblu-ai-notice-ready", ());
    Ok(())
}

#[cfg(not(windows))]
fn record_use(data: &Path, window: &str, text: &str) -> Result<()> {
    ensure!(window == "main", "Use the main window to view the AI notice.");
    let (english, chinese) = terms();
    let terms = [english, chinese].into_iter()
        .find(|terms| text == terms.trim_start_matches('\u{feff}'))
        .context("The AI terms changed. Review the current version.")?;
    if !is_accepted(data)? {
        let mut file = tempfile::NamedTempFile::new_in(data)?;
        file.write_all(terms.as_bytes())?;
        file.persist(data.join(ACCEPTED_FILE))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEGACY_TERMS: &str = include_str!("../windows-ai-terms.txt");

    #[tokio::test]
    async fn provider_work_is_only_polled_after_current_acceptance() -> Result<()> {
        let profile = tempfile::tempdir()?;
        let accepted = profile.path().join(ACCEPTED_FILE);
        let calls = std::cell::Cell::new(0);
        let request = || async {
            calls.set(calls.get() + 1);
            Ok::<_, anyhow::Error>(())
        };

        assert!(after_acceptance(profile.path(), request()).await.is_err());
        fs::write(&accepted, LEGACY_TERMS.replace("Version 2", "Version 1"))?;
        assert!(after_acceptance(profile.path(), request()).await.is_err());
        assert_eq!(calls.get(), 0);

        fs::write(&accepted, terms().0)?;
        after_acceptance(profile.path(), request()).await?;
        fs::remove_file(accepted)?;
        assert!(after_acceptance(profile.path(), request()).await.is_err());
        assert_eq!(calls.get(), 1);
        Ok(())
    }

    #[cfg(not(windows))]
    #[test]
    fn use_requires_the_current_notice_and_the_main_window() -> Result<()> {
        let profile = tempfile::tempdir()?;
        let data = profile.path();
        let current = terms().1.trim_start_matches('\u{feff}');
        for wrong in ["", LEGACY_TERMS, "read the text"] {
            assert!(record_use(data, "main", wrong).is_err());
        }
        for secondary in ["settings", "about", "viewer", "chat-test"] {
            assert!(record_use(data, secondary, current).is_err());
        }
        assert!(require_accepted(data).is_err());
        record_use(data, "main", current)?;
        record_use(data, "main", current)?;
        require_accepted(data)
    }

    #[test]
    fn ios_acceptance_requires_its_own_current_disclosure() {
        for current in [IOS_ENGLISH_TERMS, IOS_CHINESE_TERMS, ENGLISH_TERMS, CHINESE_TERMS] {
            assert!(!current.contains("your API key") && !current.contains("自配服务商"));
            assert!(current.contains("openUrain AI") && current.contains("WAV") && current.contains("MP3"));
        }
        for en in [IOS_ENGLISH_TERMS, ENGLISH_TERMS] { assert!(en.contains("Settings → Storage → AI prompt attachments")); }
        for zh in [IOS_CHINESE_TERMS, CHINESE_TERMS] { assert!(zh.contains("设置 → 存储空间 → AI 提问附件")); }
        assert!(matches_terms(IOS_ENGLISH_TERMS, IOS_ENGLISH_TERMS, IOS_CHINESE_TERMS));
        assert!(matches_terms(IOS_CHINESE_TERMS, IOS_ENGLISH_TERMS, IOS_CHINESE_TERMS));
        for other in [ENGLISH_TERMS, CHINESE_TERMS, LEGACY_TERMS] {
            assert!(!matches_terms(other, IOS_ENGLISH_TERMS, IOS_CHINESE_TERMS));
        }
    }

    #[test]
    fn missing_and_old_terms_fail_closed() -> Result<()> {
        let profile = tempfile::tempdir()?;
        assert!(ENGLISH_TERMS.contains("Version 10") && ENGLISH_TERMS.contains("web search"));
        assert!(CHINESE_TERMS.contains("第 10 版") && CHINESE_TERMS.contains("联网搜索"));
        assert!(!ENGLISH_TERMS.contains("第 10 版"));
        assert!(!CHINESE_TERMS.contains("Version 10"));
        assert!(require_accepted(profile.path()).is_err());
        let accepted = profile.path().join(ACCEPTED_FILE);
        fs::write(&accepted, "Zibblu Windows AI Terms and Privacy Notice · Version 1\n")?;
        assert!(require_accepted(profile.path()).is_err());
        let (english, chinese) = terms();
        for terms in [english, chinese] {
            fs::write(&accepted, terms)?;
            require_accepted(profile.path())?;
        }
        let old_en = english.replacen("Version ", "Previous version ", 1);
        let old_zh = chinese.replacen("第 ", "旧版 ", 1);
        for previous in [LEGACY_TERMS, &old_en, &old_zh] {
            fs::write(&accepted, previous)?;
            assert!(require_accepted(profile.path()).is_err());
        }
        Ok(())
    }
}
