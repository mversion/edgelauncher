; Edge Launcher installer hooks (Tauri NSIS).
; Before files are copied: ask a running copy to quit through its named event (Edge Launcher, or
; TrayLauncher, its name up to 2.0.1), then silently remove the older installs so there is one
; entry in Installed apps: TrayLauncher 2.0.x (Tauri NSIS, its own product name) and 1.0 (Inno).
; Settings live in %USERPROFILE%\.edgelauncher (copied by the app from %USERPROFILE%\.traylauncher)
; and are never touched by any uninstaller.

!macro EL_QUIT NAME
  ; EVENT_MODIFY_STATE = 0x0002
  System::Call 'kernel32::OpenEventW(i 0x0002, i 0, w "${NAME}") p .r0'
  ${If} $0 P<> 0
    System::Call 'kernel32::SetEvent(p r0)'
    System::Call 'kernel32::CloseHandle(p r0)'
    ; Give it a moment to save and exit before the file-in-use check.
    Sleep 1200
  ${EndIf}
!macroend

!macro EL_REMOVE_TRAYLAUNCHER
  ; Run its uninstaller in place (_?=) so this waits for it, then clear what that leaves.
  ReadRegStr $1 HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TrayLauncher" "InstallLocation"
  ${If} $1 != ""
    ; InstallLocation is stored with quotes.
    StrCpy $2 $1 1
    ${If} $2 == '"'
      StrCpy $1 $1 "" 1
      StrCpy $1 $1 -1
    ${EndIf}
    ${If} ${FileExists} "$1\uninstall.exe"
      DetailPrint "Removing TrayLauncher 2.0"
      ExecWait '"$1\uninstall.exe" /S _?=$1' $2
      Delete "$1\uninstall.exe"
      RMDir "$1"
    ${EndIf}
    DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TrayLauncher"
    DeleteRegKey HKCU "Software\mversion\TrayLauncher"
    ; Its WebView2 cache (only a cache: settings are elsewhere).
    RMDir /r "$LOCALAPPDATA\com.mversion.traylauncher"
  ${EndIf}
!macroend

!macro EL_REMOVE_INNO ROOT
  ReadRegStr $1 ${ROOT} "Software\Microsoft\Windows\CurrentVersion\Uninstall\{4C7E2B19-8D3A-4F6E-A1B5-29E0C7D84F13}_is1" "UninstallString"
  ${If} $1 != ""
    DetailPrint "Removing TrayLauncher 1.0"
    ExecWait '$1 /VERYSILENT /SUPPRESSMSGBOXES /NORESTART' $2
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro EL_QUIT "Local\EdgeLauncher.Quit"
  !insertmacro EL_QUIT "Local\TrayLauncher.Quit"
  !insertmacro EL_REMOVE_TRAYLAUNCHER
  !insertmacro EL_REMOVE_INNO HKCU
  !insertmacro EL_REMOVE_INNO HKLM
!macroend
