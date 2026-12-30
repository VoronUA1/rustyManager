; The installer, made with Inno Setup: for this user only, so Windows asks for no administrator.
; ISCC /DVersion=1.2.3 /DExe=C:\...\rustymanager.exe /O<folder> assets\setup.iss
[Setup]
AppId={{6B0C3D0E-5D0B-4F5E-9C43-0B0B6C1B7A52}
AppName=RustyManager
AppVersion={#Version}
AppVerName=RustyManager {#Version}
AppPublisher=RustyManager
AppPublisherURL=https://github.com/iagoesteevezz/rustyManager
AppSupportURL=https://github.com/iagoesteevezz/rustyManager/issues
VersionInfoVersion={#Version}
DefaultDirName={localappdata}\Programs\RustyManager
PrivilegesRequired=lowest
MinVersion=10.0.22000
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DisableProgramGroupPage=yes
DisableDirPage=yes
; `--quit` does it, icon by the clock included.
CloseApplications=no
SetupIconFile=app.ico
UninstallDisplayIcon={app}\RustyManager.exe
UninstallDisplayName=RustyManager
WizardStyle=modern dynamic
Compression=lzma2/max
SolidCompression=yes
OutputBaseFilename=RustyManager-{#Version}-x64-setup

[Languages]
Name: en; MessagesFile: compiler:Default.isl
Name: es; MessagesFile: compiler:Languages\Spanish.isl
Name: fr; MessagesFile: compiler:Languages\French.isl
Name: de; MessagesFile: compiler:Languages\German.isl
Name: it; MessagesFile: compiler:Languages\Italian.isl
Name: pt; MessagesFile: compiler:Languages\BrazilianPortuguese.isl
Name: ja; MessagesFile: compiler:Languages\Japanese.isl
#if FileExists(CompilerPath + "\Languages\ChineseSimplified.isl")
Name: zh; MessagesFile: compiler:Languages\ChineseSimplified.isl
#endif

[Tasks]
Name: startup; Description: {cm:AutoStartProgram,RustyManager}; Flags: unchecked
Name: desktop; Description: {cm:CreateDesktopIcon}; Flags: unchecked

[Files]
Source: {#Exe}; DestDir: {app}; DestName: RustyManager.exe; Flags: ignoreversion

[Icons]
Name: {userprograms}\RustyManager; Filename: {app}\RustyManager.exe
Name: {userdesktop}\RustyManager; Filename: {app}\RustyManager.exe; Tasks: desktop

[Registry]
; The same entry as the switch in Settings.
Root: HKCU; Subkey: Software\Microsoft\Windows\CurrentVersion\Run; ValueType: string; ValueName: RustyManager; ValueData: """{app}\RustyManager.exe"" --tray"; Tasks: startup

[Run]
Filename: {app}\RustyManager.exe; Description: {cm:LaunchProgram,RustyManager}; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: {app}\RustyManager.exe; Parameters: "--quit ""{app}"""; RunOnceId: Quit

[UninstallDelete]
; What an update leaves while the version before it is in use.
Type: files; Name: {app}\RustyManager.exe.old

[Code]
const Startup = 'Software\Microsoft\Windows\CurrentVersion\Run';

function PrepareToInstall(var NeedsRestart: Boolean): String;
var Code: Integer;
begin
  ExtractTemporaryFile('RustyManager.exe');
  Exec(ExpandConstant('{tmp}\RustyManager.exe'), '--quit "' + ExpandConstant('{app}') + '"', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Result := '';
end;

{ It may have been switched on from the program itself. A copy somewhere else keeps its own. }
procedure CurUninstallStepChanged(Step: TUninstallStep);
var Command: String;
begin
  if (Step = usPostUninstall) and RegQueryStringValue(HKCU, Startup, 'RustyManager', Command) and (Pos(Lowercase(ExpandConstant('{app}\')), Lowercase(Command)) > 0) then
    RegDeleteValue(HKCU, Startup, 'RustyManager');
end;
