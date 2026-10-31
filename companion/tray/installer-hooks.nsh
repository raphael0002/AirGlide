; AirGlide installer hooks (Tauri NSIS). The installer runs as an administrator (per-machine), so it
; also installs Remote Unlock: the SYSTEM service and the Windows sign-in provider. Nothing can
; unlock until the user turns Remote Unlock on in the AirGlide window and approves on the phone.
; Uninstalling removes the provider first, so the sign-in screen goes back to Windows' own options.

; Before copying files: a running Remote Unlock service from an older install may hold files the
; installer replaces. install.ps1 starts it again afterwards.
!macro NSIS_HOOK_PREINSTALL
  nsExec::ExecToLog '"$SYSDIR\sc.exe" stop AirGlideUnlock'
  Pop $0
  Sleep 2000
!macroend

!macro NSIS_HOOK_POSTINSTALL
  DetailPrint "Installing AirGlide Remote Unlock..."
  nsExec::ExecToLog '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File "$INSTDIR\unlock\install.ps1" -Install -From "$INSTDIR\unlock"'
  Pop $0
  ${If} $0 != 0
    DetailPrint "Remote Unlock was not installed (code $0). The rest of AirGlide works."
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  DetailPrint "Removing AirGlide Remote Unlock..."
  nsExec::ExecToLog '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File "$INSTDIR\unlock\install.ps1" -Uninstall'
  Pop $0
!macroend
