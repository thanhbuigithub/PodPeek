; PodPeek installer (Inno Setup 6). Do not run directly: use build-installer.ps1 in the repo root,
; which builds the app and then calls ISCC with /DAppVersion and /DAppUrl.

#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif
#ifndef AppUrl
  #define AppUrl "https://github.com"
#endif
; A different name and id give a test setup with its own folder and uninstaller. It still shares the settings and
; the "start with Windows" entry with an installed PodPeek.
#ifndef AppName
  #define AppName "PodPeek"
#endif
#ifndef AppGuid
  #define AppGuid "8F3C5B2E-4A1D-4E7B-9C6A-2D5F1E0B7A93"
#endif
#define AppExe AppName + ".exe"

[Setup]
AppId={{{#AppGuid}}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=thanhbc
AppPublisherURL={#AppUrl}
AppSupportURL={#AppUrl}/issues
AppUpdatesURL={#AppUrl}/releases
; Install for the current user only, no admin rights needed
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\{#AppName}
DisableProgramGroupPage=yes
DisableDirPage=auto
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.19041
OutputDir=..\dist
OutputBaseFilename={#AppName}-Setup-{#AppVersion}
SetupIconFile=..\Assets\PodPeek.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
VersionInfoVersion={#AppVersion}
VersionInfoProductName={#AppName}
VersionInfoDescription={#AppName} Setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "startup"; Description: "Start {#AppName} when I sign in to Windows"; GroupDescription: "Options:"
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[InstallDelete]
; Up to version 0.2 the app was a .NET program with about 240 files in this folder
Type: files; Name: "{app}\*.dll"; Check: HasDotNetVersion
Type: files; Name: "{app}\createdump.exe"; Check: HasDotNetVersion
Type: files; Name: "{app}\PodPeek.runtimeconfig.json"
Type: files; Name: "{app}\PodPeek.deps.json"

[Files]
Source: "..\target\release\PodPeek.exe"; DestDir: "{app}"; DestName: "{#AppExe}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Registry]
; Same entry the "Start with Windows" toggle in the app uses
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "{#AppName}"; ValueData: """{app}\{#AppExe}"""; Flags: uninsdeletevalue; Tasks: startup

[Run]
; The listening modes service has its own copy of the program, which has to match. Asks for administrator rights.
Filename: "{app}\{#AppExe}"; Parameters: "--modes-setup"; StatusMsg: "Updating the listening modes service..."; Check: HasListeningModes
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/F /IM {#AppExe}"; Flags: runhidden; RunOnceId: "StopPodPeek"

[Code]
function HasDotNetVersion(): Boolean;
begin
  Result := FileExists(ExpandConstant('{app}\PodPeek.deps.json'));
end;

function HasListeningModes(): Boolean;
begin
  Result := FileExists(ExpandConstant('{commonpf64}\PodPeek Listening Modes\PodPeekModes.exe'));
end;

procedure StopPodPeek();
var
  ResultCode: Integer;
begin
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM {#AppExe}', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Sleep(400);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  // The app runs in the background in the system tray, so it must be closed before files are overwritten
  StopPodPeek();
  Result := '';
end;

// The service gives the Bluetooth adapter back to its own driver before it goes. Asks for administrator rights.
procedure RemoveListeningModes();
var
  ResultCode: Integer;
begin
  while HasListeningModes() do
  begin
    if Exec(ExpandConstant('{app}\{#AppExe}'), '--modes-remove', '', SW_HIDE, ewWaitUntilTerminated, ResultCode)
      and (ResultCode = 0) then
      Exit;
    if SuppressibleMsgBox('The listening modes service could not be removed. It needs administrator rights.',
      mbError, MB_RETRYCANCEL, IDCANCEL) = IDCANCEL then
      Exit;
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
  begin
    StopPodPeek();
    RemoveListeningModes();
  end;
  // The user can enable start-with-Windows from inside the app (not via the installer): remove it on uninstall too
  if CurUninstallStep = usPostUninstall then
    RegDeleteValue(HKEY_CURRENT_USER, 'Software\Microsoft\Windows\CurrentVersion\Run', '{#AppName}');
end;
