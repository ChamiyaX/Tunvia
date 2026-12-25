; SPDX-License-Identifier: GPL-3.0-or-later
; The service must be stopped before its files are replaced (Tauri issue #15134).

!macro NSIS_HOOK_PREINSTALL
  ${If} ${FileExists} "$INSTDIR\tunvia-service.exe"
    nsExec::ExecToLog '"$INSTDIR\tunvia-service.exe" stop --wait'
    Pop $0
    ${If} $0 != 0
      MessageBox MB_OK|MB_ICONSTOP "Tunvia's helper could not be stopped. Restart Windows and run the installer again." /SD IDOK
      Abort
    ${EndIf}
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; Fails on purpose outside Program Files, where a normal user could replace the helper.
  nsExec::ExecToLog '"$INSTDIR\tunvia-service.exe" install --start'
  Pop $0
  ${If} $0 != 0
    MessageBox MB_OK|MB_ICONEXCLAMATION "Tunvia's helper could not be started. Tunvia must be installed inside Program Files. If it is, open Tunvia and choose Repair." /SD IDOK
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  nsExec::ExecToLog '"$INSTDIR\tunvia-service.exe" uninstall --wait'
  Pop $0
  ; The local proxy is gone now, so Windows must not be left pointing to it.
  nsExec::ExecToLog '"$INSTDIR\tunvia.exe" --restore-proxy'
  Pop $0
!macroend

; Choosing Cancel at "Tunvia is running" stops here after the helper was already stopped or
; removed. The program files are still in place, so bring it back.
Function .onInstFailed
  ${If} ${FileExists} "$INSTDIR\tunvia-service.exe"
    nsExec::ExecToLog '"$INSTDIR\tunvia-service.exe" install --start'
    Pop $0
  ${EndIf}
FunctionEnd

Function un.onUninstFailed
  ${If} ${FileExists} "$INSTDIR\tunvia-service.exe"
    nsExec::ExecToLog '"$INSTDIR\tunvia-service.exe" install --start'
    Pop $0
  ${EndIf}
FunctionEnd
