; Custom Download Manager's Windows installer (Inno Setup 6). Built by tools/installer/build.ps1,
; which passes /DAppVersion=..., /DArch=... and /DBin=... and, when a certificate is set up,
; /DSign with /Smdmsign=...
;
; Install for the current user (no administrator rights, %LOCALAPPDATA%\Programs) or for
; everyone (Program Files); the wizard asks. Tasks: browser integration (native messaging host
; for Chromium browsers), .torrent files and magnet links, start with Windows, a
; desktop shortcut. A running CDM is asked to save and quit first (/exit). Uninstalling asks
; whether to keep the download list and settings.

#ifndef AppVersion
  #define AppVersion "0.8.3"
#endif
#define AppName "Custom Download Manager"
#define AppExe "customdownloadmanager.exe"
#define HostExe "customdownloadmanager-nmhost.exe"
#define Root "..\.."
; The processor (build.ps1 -Arch): x64, arm64 or x86, an installer each; and the folder its
; programs were built in (target\<Rust's target>\release).
#ifndef Arch
  #define Arch "x64"
#endif
#ifndef Bin
  #define Bin Root + "\target\x86_64-pc-windows-msvc\release"
#endif

[Setup]
; Never change AppId: upgrades and the uninstaller find the installation by it.
AppId={{D65E1554-AB9A-46B1-A7B1-7CBA74E5AE61}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=Kaan Dinç
AppPublisherURL=https://github.com/kaan0d/custom-download-manager
AppSupportURL=https://github.com/kaan0d/custom-download-manager/issues
AppUpdatesURL=https://github.com/kaan0d/custom-download-manager/releases
AppCopyright=Copyright (C) 2026 Ahmed Nefzaoui; modifications (C) 2026 Kaan Dinç
DefaultDirName={autopf}\{#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
; The Run entry is the installing user's, also when installing for everyone.
UsedUserAreasWarning=no
; One installer per processor, all with the same AppId: the ARM64 one run on a Windows on ARM PC
; that has the x64 one replaces it in place. x64 runs on x64 Windows and, emulated, on Windows 11
; on ARM; ARM64 on Windows on ARM only; the 32-bit one on 32-bit Windows only (x86os): on a 64-bit
; one it would replace a per-user x64 copy (which would then update to the 32-bit files for good)
; or add a second copy in Program Files (x86). There Setup refuses with its own message, which
; names the processors it is for.
#if Arch == "arm64"
ArchitecturesAllowed=arm64
ArchitecturesInstallIn64BitMode=arm64
#elif Arch == "x86"
ArchitecturesAllowed=x86os
#else
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
#endif
MinVersion=10.0
WizardStyle=modern
SetupIconFile={#Root}\crates\app\assets\icons\app\cdm.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
OutputDir={#Root}\target\dist
; x64's name carries no processor.
#if Arch == "x64"
OutputBaseFilename=CustomDownloadManager-{#AppVersion}-setup
#else
OutputBaseFilename=CustomDownloadManager-{#AppVersion}-setup-{#Arch}
#endif
; A 64 MB dictionary (#25): an 8 MB one (lzma2/max) only finds what repeats close by in the
; solid archive. A few MB smaller; building needs about 750 MB of memory, installing 64 MB.
Compression=lzma2/ultra64
SolidCompression=yes
ChangesAssociations=yes
; A running CDM is asked to quit by [Code] (it holds the mutex CustomDownloadManager.Running);
; AppMutex isn't used because it would refuse to start before that. Restart Manager is the
; fallback for anything else holding the files (a browser running the host).
CloseApplications=yes
VersionInfoVersion={#AppVersion}
VersionInfoCompany=Kaan Dinç
VersionInfoDescription={#AppName} setup
VersionInfoProductName={#AppName}
#ifdef Sign
SignTool=mdmsign
SignedUninstaller=yes
  #define SignFlag "signonce"
#else
  #define SignFlag ""
#endif
; Signed outside Inno Setup (signpath.ps1): it writes the uninstaller there to be signed, and
; takes it from there once it is.
#ifdef UninstallerDir
SignedUninstaller=yes
SignedUninstallerDir={#UninstallerDir}
#endif

; English only.
[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
english.TaskBrowser=Set up &browser integration (Chrome, Edge, Brave)
english.TaskTorrents=Open .&torrent files and magnet links with {#AppName}
english.TaskStartup=Start {#AppName} when &Windows starts
english.TaskGroupOther=Other:
english.Launch=Start {#AppName}
english.KeepData=Also delete your download list and settings?%n%nYour downloaded files are not touched either way.

; 32-bit Windows' setup run on 64-bit Windows (x86os above): which setup to take instead.
#if Arch == "x86"
[Messages]
english.WindowsVersionNotSupported=This is the setup for 32-bit Windows, and this computer runs 64-bit Windows. Download CustomDownloadManager-{#AppVersion}-setup.exe instead (or CustomDownloadManager-{#AppVersion}-setup-arm64.exe on a Windows on ARM PC).
#endif

[Tasks]
Name: "browser"; Description: "{cm:TaskBrowser}"
Name: "torrents"; Description: "{cm:TaskTorrents}"
Name: "startup"; Description: "{cm:TaskStartup}"
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:TaskGroupOther}"; Flags: unchecked

[Files]
Source: "{#Bin}\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion {#SignFlag}
Source: "{#Bin}\{#HostExe}"; DestDir: "{app}"; Flags: ignoreversion {#SignFlag}
; The extension, for "Load unpacked" (Chromium, Developer mode).
Source: "{#Root}\target\extension\chromium\*"; DestDir: "{app}\extension\chromium"; Flags: ignoreversion recursesubdirs
Source: "{#Root}\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "{#Root}\ATTRIBUTION.md"; DestDir: "{app}"; DestName: "ATTRIBUTION.txt"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Registry]
; Start with Windows: the same value Options -> "Launch on startup" writes and reads, with the
; argument that starts CDM in the notification area (#226; win32.rs startup_command).
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "CustomDownloadManager"; ValueData: """{app}\{#AppExe}"" /startup"; Flags: uninsdeletevalue; Tasks: startup; Check: FirstInstall
; The "torrents" task, ticked or not: Torrent settings' switch on the app's first start that hasn't
; decided it (#1058: it then also decides whether the browser hands .torrent downloads over;
; settings.rs settle_torrent_handler). Only read, once.
Root: HKCU; Subkey: "Software\CustomDownloadManager"; ValueType: string; ValueName: "InstallTorrents"; ValueData: "1"; Flags: uninsdeletevalue uninsdeletekeyifempty; Tasks: torrents
Root: HKCU; Subkey: "Software\CustomDownloadManager"; ValueType: string; ValueName: "InstallTorrents"; ValueData: "0"; Flags: uninsdeletevalue uninsdeletekeyifempty; Tasks: not torrents
; A first install's choice, applied once by the app: it wins over a list kept from before.
Root: HKCU; Subkey: "Software\CustomDownloadManager"; ValueType: string; ValueName: "SetupTorrents"; ValueData: "1"; Flags: uninsdeletevalue uninsdeletekeyifempty; Tasks: torrents; Check: FirstInstall
Root: HKCU; Subkey: "Software\CustomDownloadManager"; ValueType: string; ValueName: "SetupTorrents"; ValueData: "0"; Flags: uninsdeletevalue uninsdeletekeyifempty; Tasks: not torrents; Check: FirstInstall
; .torrent files and magnet links (HKA: the user's or everyone's classes, as installed). These and
; the startup value are written on the first install only: an update (its tasks taken from the
; last install) must not undo what the user since turned off in the app. Uninstall still removes
; them: the first install's log is kept, and [Code] removes the app's own.
Root: HKA; Subkey: "Software\Classes\CustomDownloadManager.Torrent"; ValueType: string; ValueName: ""; ValueData: "Torrent file"; Flags: uninsdeletekey; Tasks: torrents; Check: FirstInstall
Root: HKA; Subkey: "Software\Classes\CustomDownloadManager.Torrent\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\{#AppExe},0"; Tasks: torrents; Check: FirstInstall
Root: HKA; Subkey: "Software\Classes\CustomDownloadManager.Torrent\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExe}"" ""%1"""; Tasks: torrents; Check: FirstInstall
Root: HKA; Subkey: "Software\Classes\.torrent"; ValueType: string; ValueName: ""; ValueData: "CustomDownloadManager.Torrent"; Flags: uninsdeletekeyifempty; Tasks: torrents; Check: FirstInstall
Root: HKA; Subkey: "Software\Classes\.torrent\OpenWithProgids"; ValueType: string; ValueName: "CustomDownloadManager.Torrent"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty; Tasks: torrents; Check: FirstInstall
Root: HKA; Subkey: "Software\Classes\magnet"; ValueType: string; ValueName: ""; ValueData: "URL:Magnet link"; Tasks: torrents; Check: FirstInstall
Root: HKA; Subkey: "Software\Classes\magnet"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""; Tasks: torrents; Check: FirstInstall
Root: HKA; Subkey: "Software\Classes\magnet\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\{#AppExe},0"; Tasks: torrents; Check: FirstInstall
Root: HKA; Subkey: "Software\Classes\magnet\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExe}"" ""%1"""; Tasks: torrents; Check: FirstInstall
; Windows' Default apps (#1091): CDM listed for MAGNET and .torrent, where the user picks it (a
; choice recorded there for another program stays first, and no program may change it). The
; same keys and names as win32.rs set_torrent_handlers; ApplicationName matches the
; RegisteredApplications value's name, and each association has an CDM-only ProgID. The app
; writes its description for the user's own registration.
Root: HKA; Subkey: "Software\Classes\CustomDownloadManager.Magnet"; ValueType: string; ValueName: ""; ValueData: "URL:Magnet link"; Flags: uninsdeletekey; Tasks: torrents; Check: FirstInstall
Root: HKA; Subkey: "Software\Classes\CustomDownloadManager.Magnet"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""; Tasks: torrents; Check: FirstInstall
Root: HKA; Subkey: "Software\Classes\CustomDownloadManager.Magnet\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExe}"",0"; Tasks: torrents; Check: FirstInstall
Root: HKA; Subkey: "Software\Classes\CustomDownloadManager.Magnet\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExe}"" ""%1"""; Tasks: torrents; Check: FirstInstall
Root: HKA; Subkey: "Software\CustomDownloadManager\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "{#AppName}"; Flags: uninsdeletekey; Tasks: torrents; Check: FirstInstall
Root: HKA; Subkey: "Software\CustomDownloadManager\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Downloads files, videos and torrents"; Tasks: torrents; Check: FirstInstall
Root: HKA; Subkey: "Software\CustomDownloadManager\Capabilities"; ValueType: string; ValueName: "ApplicationIcon"; ValueData: """{app}\{#AppExe}"",0"; Tasks: torrents; Check: FirstInstall
Root: HKA; Subkey: "Software\CustomDownloadManager\Capabilities\FileAssociations"; ValueType: string; ValueName: ".torrent"; ValueData: "CustomDownloadManager.Torrent"; Tasks: torrents; Check: FirstInstall
Root: HKA; Subkey: "Software\CustomDownloadManager\Capabilities\UrlAssociations"; ValueType: string; ValueName: "magnet"; ValueData: "CustomDownloadManager.Magnet"; Tasks: torrents; Check: FirstInstall
Root: HKA; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "{#AppName}"; ValueData: "Software\CustomDownloadManager\Capabilities"; Flags: uninsdeletevalue; Tasks: torrents; Check: FirstInstall

[Run]
Filename: "{app}\{#HostExe}"; Parameters: "--register"; Flags: runhidden; Tasks: browser; Check: not IsAdminInstallMode
Filename: "{app}\{#HostExe}"; Parameters: "--register --all-users"; Flags: runhidden; Tasks: browser; Check: IsAdminInstallMode
Filename: "{app}\{#AppExe}"; Description: "{cm:Launch}"; Flags: nowait postinstall skipifsilent
; The app's own Update runs this setup silently with /RELAUNCH: the new version starts by itself.
Filename: "{app}\{#AppExe}"; Description: "{cm:Launch}"; Flags: nowait postinstall runasoriginaluser skipifnotsilent; Check: RelaunchAsked

[UninstallRun]
Filename: "{app}\{#HostExe}"; Parameters: "--unregister"; Flags: runhidden; RunOnceId: "UnregisterUser"; Check: not IsAdminInstallMode
Filename: "{app}\{#HostExe}"; Parameters: "--unregister --all-users"; Flags: runhidden; RunOnceId: "UnregisterAll"; Check: IsAdminInstallMode

[UninstallDelete]
Type: files; Name: "{app}\com.customdownloadmanager.host*.json"
Type: files; Name: "{app}\com.customdownloadmanager.host*.json"

[Code]
const
  RunningMutex = 'CustomDownloadManager.Running';

var
  WasRunning, Installed: Boolean;

{ The app's own Update runs this setup with no window and /RELAUNCH: it starts the new version
  at the end, and the old one again when the setup fails after asking it to quit. }
function RelaunchAsked(): Boolean;
var
  I: Integer;
begin
  Result := False;
  for I := 1 to ParamCount do
    if CompareText(ParamStr(I), '/RELAUNCH') = 0 then
      Result := True;
end;

{ Ask a running CDM to save and quit, and wait up to 30 s for it (it stops what it downloads
  and saves its list). }
procedure ExitRunningApp(Exe: String);
var
  Code, Waited: Integer;
begin
  if CheckForMutexes(RunningMutex) and FileExists(Exe) then
  begin
    Exec(Exe, '/exit', '', SW_HIDE, ewWaitUntilTerminated, Code);
    Waited := 0;
    while CheckForMutexes(RunningMutex) and (Waited < 30000) do
    begin
      Sleep(250);
      Waited := Waited + 250;
    end;
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    Installed := True;
end;

{ The setup stopped after it had asked CDM to quit, for an update that asked to start it: the
  version that was running starts again, and says at its start that the update failed. }
procedure DeinitializeSetup();
var
  Code: Integer;
  Exe: String;
begin
  if RelaunchAsked() and WasRunning and (not Installed) then
  begin
    Exe := ExpandConstant('{app}\{#AppExe}');
    if FileExists(Exe) and not CheckForMutexes(RunningMutex) then
      Exec(Exe, '', '', SW_SHOW, ewNoWait, Code);
  end;
end;

{ Over an installed copy the wizard is an update: no folder or task pages (the earlier choices
  stay), and its button says so. }
var
  Upgrading: Boolean;

procedure InitializeWizard();
begin
  Upgrading := RegKeyExists(HKA, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{D65E1554-AB9A-46B1-A7B1-7CBA74E5AE61}_is1');
end;

function FirstInstall(): Boolean;
begin
  Result := not Upgrading;
end;

function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := Upgrading and ((PageID = wpSelectDir) or (PageID = wpSelectTasks));
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if Upgrading and (CurPageID = wpReady) then
  begin
    WizardForm.PageNameLabel.Caption := 'Ready to update';
    WizardForm.PageDescriptionLabel.Caption := 'Update {#AppName} to version {#AppVersion}. Your settings and downloads stay.';
    WizardForm.NextButton.Caption := '&Update';
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  WasRunning := CheckForMutexes(RunningMutex);
  ExitRunningApp(ExpandConstant('{app}\{#AppExe}'));
  { Still busy after the wait: stop here, and never close it by force over its downloads (the
    Restart Manager would). The update can be run again. }
  if CheckForMutexes(RunningMutex) then
    Result := 'Custom Download Manager did not close in time. Let it finish what it is doing, then update again.';
end;

function InitializeUninstall(): Boolean;
begin
  ExitRunningApp(ExpandConstant('{app}\{#AppExe}'));
  Result := True;
end;

{ Remove a class key only while it still points at us (another program may have taken over
  magnet links or .torrent files since). }
procedure ForgetIfOurs(Key, Ours: String);
var
  Value: String;
begin
  if RegQueryStringValue(HKA, Key + '\shell\open\command', '', Value) and (Pos(Lowercase(Ours), Lowercase(Value)) > 0) then
    RegDeleteKeyIncludingSubkeys(HKA, Key);
end;

{ Asked before the files go (the sign-ins are removed by CDM itself), the list and settings
  removed after. A silent uninstall keeps both. }
var
  RemoveData: Boolean;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Value, Data: String;
begin
  Data := ExpandConstant('{userappdata}\customdownloadmanager');
  if CurUninstallStep = usUninstall then
  begin
    ForgetIfOurs('Software\Classes\magnet', ExpandConstant('{app}\{#AppExe}'));
    if RegQueryStringValue(HKA, 'Software\Classes\.torrent', '', Value) and (CompareText(Value, 'CustomDownloadManager.Torrent') = 0) then
      RegDeleteValue(HKA, 'Software\Classes\.torrent', '');
    { Default apps (#1091): what the app registered for this user (Torrent settings' switch),
      also when this install was everyone's. }
    if RegQueryStringValue(HKCU, 'Software\RegisteredApplications', '{#AppName}', Value) and (CompareText(Value, 'Software\CustomDownloadManager\Capabilities') = 0) then
      RegDeleteValue(HKCU, 'Software\RegisteredApplications', '{#AppName}');
    RegDeleteKeyIncludingSubkeys(HKCU, 'Software\CustomDownloadManager\Capabilities');
    { The app's own (Torrent settings' switch, Launch on startup), set or not by this setup. }
    if RegQueryStringValue(HKCU, 'Software\Classes\CustomDownloadManager.Torrent\shell\open\command', '', Value) and (Pos(Lowercase(ExpandConstant('{app}\{#AppExe}')), Lowercase(Value)) > 0) then
      RegDeleteKeyIncludingSubkeys(HKCU, 'Software\Classes\CustomDownloadManager.Torrent');
    if RegQueryStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'CustomDownloadManager', Value) and (Pos(Lowercase(ExpandConstant('{app}\{#AppExe}')), Lowercase(Value)) > 0) then
      RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'CustomDownloadManager');
    if RegQueryStringValue(HKCU, 'Software\Classes\CustomDownloadManager.Magnet\shell\open\command', '', Value) and (Pos(Lowercase(ExpandConstant('{app}\{#AppExe}')), Lowercase(Value)) > 0) then
      RegDeleteKeyIncludingSubkeys(HKCU, 'Software\Classes\CustomDownloadManager.Magnet');
    RemoveData := False;
    if DirExists(Data) and not UninstallSilent() then
      RemoveData := MsgBox(CustomMessage('KeepData'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES;
  end;
  if (CurUninstallStep = usPostUninstall) and RemoveData then
    DelTree(Data, True, True, True);
end;
