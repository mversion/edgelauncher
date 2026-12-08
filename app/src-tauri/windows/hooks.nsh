; TrayLauncher installer hooks (Tauri NSIS).
; Before files are copied: ask a running TrayLauncher (1.0 or 2.0) to quit through its named
; event, then silently remove an Inno-installed 1.0 so there is one entry in Installed apps.
; Settings live in %USERPROFILE%\.traylauncher and are never touched by either uninstaller.

!macro TL_QUIT_RUNNING
  ; EVENT_MODIFY_STATE = 0x0002
  System::Call 'kernel32::OpenEventW(i 0x0002, i 0, w "Local\TrayLauncher.Quit") p .r0'
  ${If} $0 P<> 0
    System::Call 'kernel32::SetEvent(p r0)'
    System::Call 'kernel32::CloseHandle(p r0)'
    ; Give it a moment to save and exit before the file-in-use check.
    Sleep 1200
  ${EndIf}
!macroend

!macro TL_REMOVE_INNO ROOT
  ReadRegStr $1 ${ROOT} "Software\Microsoft\Windows\CurrentVersion\Uninstall\{4C7E2B19-8D3A-4F6E-A1B5-29E0C7D84F13}_is1" "UninstallString"
  ${If} $1 != ""
    DetailPrint "Removing TrayLauncher 1.0"
    ExecWait '$1 /VERYSILENT /SUPPRESSMSGBOXES /NORESTART' $2
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro TL_QUIT_RUNNING
  !insertmacro TL_REMOVE_INNO HKCU
  !insertmacro TL_REMOVE_INNO HKLM
!macroend
