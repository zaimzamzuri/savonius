; What the installer does beyond Tauri's own template. https://v2.tauri.app/distribute/windows-installer/#extending-the-installer
; What it says stands here for the first and the last page, and in installer-english.nsh for everything else.

!define MUI_WELCOMEPAGE_TITLE "Welcome to ${PRODUCTNAME}"
!define MUI_WELCOMEPAGE_TEXT "${PRODUCTNAME} puts the free allowances of cloud AI services to work for you: chats, code and whole projects, from your own desktop.$\r$\n$\r$\nIt is installed for you only and needs no administrator rights. Your chats, settings and projects are kept on this computer.$\r$\n$\r$\nClick Next to go on."
!define MUI_UNCONFIRMPAGE_TEXT_TOP "${PRODUCTNAME} will be removed from this computer. Your chats, settings and keys stay for the next time, unless you tick the box below."

Var LastWords ; of the last page

; An update leaves everything in its place, so that is what is chosen when an older version is found. Tauri's template
; would first offer to uninstall that version, with a box for deleting all conversations.
!define MUI_CUSTOMFUNCTION_GUIINIT ChooseUpdate
!macro NSIS_HOOK_PREFINISHPAGE
  ; These are here and not at the top because they use names that the template only knows by now.
  Function ChooseUpdate
    StrCpy $LastWords "Connect a free provider when you open it, or look around first with the built-in practice answers. They need no key."
    ReadRegStr $ExistingVersion SHCTX "${UNINSTKEY}" "DisplayVersion"
    ${IfThen} $ExistingVersion != "" ${|} StrCpy $LastWords "Your chats, settings and keys are where you left them." ${|}
    ${If} $ExistingVersion != ""
    ${AndIf} $ExistingVersion != "${VERSION}"
      StrCpy $ReinstallPageCheck 2
    ${EndIf}
  FunctionEnd

  ; Whoever removed the shortcut from the desktop does not get it back with an update.
  Function LeaveDesktopAlone
    ${If} $ExistingVersion != ""
    ${AndIfNot} ${FileExists} "$DESKTOP\${PRODUCTNAME}.lnk"
      StrCpy $0 0
      ${Do}
        FindWindow $0 "#32770" "" $HWNDPARENT $0 ; the page before this one can still be there
        ${IfThen} $0 = 0 ${|} ${Break} ${|}
        GetDlgItem $1 $0 1204 ; the second box of the last page: picture 1200, title, text, "open", "shortcut"
        ${IfThen} $1 <> 0 ${|} SendMessage $1 ${BM_SETCHECK} ${BST_UNCHECKED} 0 ${|}
      ${Loop}
    ${EndIf}
  FunctionEnd
  !define MUI_PAGE_CUSTOMFUNCTION_SHOW LeaveDesktopAlone

  ; When everything went well there is nothing to read on the page with the progress bar.
  !undef MUI_FINISHPAGE_NOAUTOCLOSE
  !define MUI_FINISHPAGE_TITLE "${PRODUCTNAME} is ready"
  !define MUI_FINISHPAGE_TEXT "$LastWords"
  !define MUI_FINISHPAGE_RUN_TEXT "Open ${PRODUCTNAME}"
!macroend

; Takes the app out of the start of Windows and out of the PATH. The keys go only together with all other data, when the
; user ticks the box for that.
!macro NSIS_HOOK_PREUNINSTALL
  ${If} $UpdateMode <> 1
    ; An open app is closed first: whoever says "Cancel" to that must still have everything, above all the keys.
    !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
    ${If} $DeleteAppDataCheckboxState = 1
      nsExec::Exec '"$INSTDIR\${MAINBINARYNAME}.exe" --clean-up --with-keys'
    ${Else}
      nsExec::Exec '"$INSTDIR\${MAINBINARYNAME}.exe" --clean-up'
    ${EndIf}
    Pop $0
  ${EndIf}
!macroend
