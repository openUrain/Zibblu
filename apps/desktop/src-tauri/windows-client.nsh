; Tauri includes this hook before declaring its wizard pages. Use the same
; UTF-8 BOM files for the localized, scrollable page, receipt and About.
!define ZIBBLU_TERMS_DIR "${__FILEDIR__}"
LicenseLangString ZibbluTerms 1033 "${ZIBBLU_TERMS_DIR}\windows-ai-terms.en.txt"
LicenseLangString ZibbluTerms 2052 "${ZIBBLU_TERMS_DIR}\windows-ai-terms.zh-CN.txt"
LangString ZibbluTermsTitle 1033 "Zibblu AI terms and privacy"
LangString ZibbluTermsTitle 2052 "Zibblu AI 服务条款与隐私说明"
LangString ZibbluTermsIntro 1033 "Please read these terms before installing Zibblu."
LangString ZibbluTermsIntro 2052 "请在安装 Zibblu 前阅读以下条款。"
LangString ZibbluTermsInstall 1033 "By installing Zibblu you agree to these terms. To decline, cancel Setup."
LangString ZibbluTermsInstall 2052 "安装 Zibblu 即表示同意以上条款。如不同意，请取消安装。"

Var ZibbluTermsSeen
Function ZibbluTermsLeave
  StrCpy $ZibbluTermsSeen 1
FunctionEnd

; Use the native license page here. Tauri defines the MUI icons later.
Function ZibbluTermsShow
  !insertmacro MUI_HEADER_TEXT "$(ZibbluTermsTitle)" "$(ZibbluTermsIntro)"
  FindWindow $0 "#32770" "" $HWNDPARENT
  GetDlgItem $0 $0 1040
  SendMessage $0 ${WM_SETTEXT} 0 "STR:$(ZibbluTermsIntro)"
FunctionEnd

PageEx license
  PageCallbacks SkipIfPassive ZibbluTermsShow ZibbluTermsLeave
  LicenseData "$(ZibbluTerms)"
  LicenseText "$(ZibbluTermsInstall)" "$(^NextBtn)"
PageExEnd

LangString ZibbluWelcomeTitle 1033 "Install Zibblu for Windows"
LangString ZibbluWelcomeTitle 2052 "安装 Zibblu Windows 客户端"
LangString ZibbluWelcomeText 1033 "After installation, you can read the AI terms in Settings → About and manage data access in Settings → AI assistants."
LangString ZibbluWelcomeText 2052 "安装后可在「设置 → 关于」查看 AI 条款，在「设置 → AI 助理」管理数据权限。"
!define MUI_WELCOMEPAGE_TITLE "$(ZibbluWelcomeTitle)"
!define MUI_WELCOMEPAGE_TEXT "$(ZibbluWelcomeText)"

; The last step in Tauri's install section. Cancelling the wizard or
; skipping the page in silent/passive mode cannot accept a new version.
!macro NSIS_HOOK_POSTINSTALL
  ${If} $ZibbluTermsSeen = 1
    CreateDirectory "$LOCALAPPDATA\${BUNDLEID}"
    ${If} $LANGUAGE = 2052
      File "/oname=$LOCALAPPDATA\${BUNDLEID}\accepted-ai-terms.txt" "${ZIBBLU_TERMS_DIR}\windows-ai-terms.zh-CN.txt"
    ${Else}
      File "/oname=$LOCALAPPDATA\${BUNDLEID}\accepted-ai-terms.txt" "${ZIBBLU_TERMS_DIR}\windows-ai-terms.en.txt"
    ${EndIf}
  ${EndIf}
!macroend
