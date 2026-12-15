; Alien Panel runs as administrator and this installer as the user, so the installer's own
; "app is running" check can't close it (permission denied). Ask the app to quit through
; its named event first (see src/system/quit_signal.rs): it hands the fans back to the
; BIOS, restores AWCC and Turbo, and exits. Then wait up to 15 s for it to be gone.

!macro AlienPanelAskToQuit
  System::Call 'kernel32::OpenEventW(i 0x100002, i 0, w "Local\AlienControlPanelQuit") p .r0'
  ${If} $0 P<> 0
    DetailPrint "Closing Alien Control Panel..."
    System::Call 'kernel32::SetEvent(p r0)'
    System::Call 'kernel32::CloseHandle(p r0)'
    StrCpy $1 0
    ${Do}
      Sleep 250
      nsis_tauri_utils::FindProcess "${MAINBINARYNAME}.exe"
      Pop $2
      ${If} $2 <> 0
        ${Break}
      ${EndIf}
      IntOp $1 $1 + 1
    ${LoopUntil} $1 >= 60
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro AlienPanelAskToQuit
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro AlienPanelAskToQuit
!macroend
