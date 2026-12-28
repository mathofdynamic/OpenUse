; Installing over an older OpenUse is an update: no questions, just the progress.
; Without this, Tauri's installer asks whether to uninstall the old version.
;
; This file is included before the installer declares its variables, so the
; function sits in a hook that is put in place later. Windows' own page order
; does the rest: every page is skipped in passive mode.

!define MUI_CUSTOMFUNCTION_GUIINIT UpdateWithoutQuestions
Var IsUpdate

!macro NSIS_HOOK_PREFINISHPAGE
  Function UpdateWithoutQuestions
    ReadRegStr $R0 SHCTX "${UNINSTKEY}" "DisplayVersion"
    ${If} $R0 != ""
      nsis_tauri_utils::SemverCompare "${VERSION}" $R0
      Pop $R1
      ; Going back to an older version is still asked about.
      ${If} $R1 >= 0
        StrCpy $IsUpdate 1
        ; Closes a running OpenUse and shows no pages.
        StrCpy $PassiveMode 1
        ; Leaves the shortcuts as the user has them.
        StrCpy $UpdateMode 1
      ${EndIf}
    ${EndIf}
  FunctionEnd
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ${If} $IsUpdate = 1
    nsis_tauri_utils::RunAsUser "$INSTDIR\${MAINBINARYNAME}.exe" ""
  ${EndIf}
!macroend
