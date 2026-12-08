; Inno Setup script for TrayLauncher. Built by build.ps1, which passes /DAppVersion.
#ifndef PackageDir
  #define PackageDir "publish"
#endif
#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
; Test builds override these so they can be installed next to the real app.
#ifndef AppName
  #define AppName "TrayLauncher"
#endif
#ifndef AppGuid
  #define AppGuid "4C7E2B19-8D3A-4F6E-A1B5-29E0C7D84F13"
#endif

[Setup]
AppId={{{#AppGuid}}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=Bilgin Ozkan
AppPublisherURL=https://mversion.com/apps/traylauncher/
AppSupportURL=https://github.com/mversion/traylauncher
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
; Installs for the current user without an admin prompt; the dialog lets
; you choose "all users" (Program Files) instead.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputDir=installer
OutputBaseFilename=TrayLauncher-Setup-{#AppVersion}
SetupIconFile=Assets\app.ico
UninstallDisplayIcon={app}\TrayLauncher.exe
UninstallDisplayName={#AppName}
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes

[Tasks]
Name: "startup"; Description: "Start TrayLauncher when I sign in to Windows"
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
; Upgrades replace the program files; settings in %USERPROFILE%\.traylauncher are never touched.
Source: "{#PackageDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Registry]
; The app also adds or removes this itself ("Start with Windows" in its menu); removed on uninstall.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "TrayLauncher"; ValueData: """{app}\TrayLauncher.exe"""; Tasks: startup; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "TrayLauncher"; Flags: uninsdeletevalue dontcreatekey

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\TrayLauncher.exe"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\TrayLauncher.exe"; Tasks: desktopicon

[Run]
; Close a copy that is still running (including one started from somewhere else), then start this one.
Filename: "{app}\TrayLauncher.exe"; Parameters: "--quit"; Flags: runhidden waituntilterminated
Filename: "{app}\TrayLauncher.exe"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent
; The built-in updater runs this installer silently with /UPDATE=1: start the new version again.
Filename: "{app}\TrayLauncher.exe"; Flags: nowait runasoriginaluser; Check: IsUpdate

[Code]
function IsUpdate: Boolean;
begin
  Result := ExpandConstant('{param:UPDATE|0}') = '1';
end;

// A running copy closes itself when started again with --quit.
procedure QuitRunningApp;
var
  ResultCode: Integer;
begin
  if FileExists(ExpandConstant('{app}\TrayLauncher.exe')) then
  begin
    Exec(ExpandConstant('{app}\TrayLauncher.exe'), '--quit', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
    Sleep(1500);
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  // The app quits right after starting the update; give it a moment to let go of its files.
  if IsUpdate then
    Sleep(2000);
  QuitRunningApp;
  Result := '';
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    QuitRunningApp;
end;
