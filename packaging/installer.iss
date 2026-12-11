; Inno Setup script for Rift-Agent.
;
; Driven by packaging/package-windows.ps1 -Installer, which passes the stage
; folder, the version and the output folder on the command line:
;
;   ISCC.exe /DStage=... /DVersion=0.1.0 /DOutDir=... /DRepoRoot=... installer.iss
;
; Per-user install (no UAC): the client is a single exe plus its resources and
; has no service or machine-wide state, so asking for admin would only buy a
; prompt. `PrivilegesRequired=lowest` keeps a silent install working as a normal
; user, which is also what the self test relies on.

#ifndef Stage
  #error Pass /DStage=<folder to install from>
#endif
#ifndef Version
  #error Pass /DVersion=<version>
#endif
#ifndef OutDir
  #error Pass /DOutDir=<where the setup exe lands>
#endif
#ifndef RepoRoot
  #error Pass /DRepoRoot=<repository root>
#endif

#define AppName "Rift-Agent"
#define AppExeName "rift-agent.exe"
#define AppPublisher "Rift-Agent"
#define AppUrl "https://github.com/blankTwo/Rift-Agent"

[Setup]
; A fixed AppId is what makes an upgrade replace the previous install instead of
; sitting next to it. It must never change.
AppId=8f2b19c4-3e57-4a61-9d0b-6c1f7a5e2b84
AppName={#AppName}
AppVersion={#Version}
AppVerName={#AppName} {#Version}
AppPublisher={#AppPublisher}
AppPublisherURL={#AppUrl}
AppSupportURL={#AppUrl}
AppUpdatesURL={#AppUrl}
DefaultDirName={localappdata}\Programs\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir={#OutDir}
OutputBaseFilename=Rift-Agent-{#Version}-win-x64-setup
SetupIconFile={#RepoRoot}\assets\icon.ico
UninstallDisplayIcon={app}\{#AppExeName}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
; The exe and its resources are a single folder; nothing is registered as a
; shared component, so a user who deletes the folder has uninstalled it.
Uninstallable=yes

[Languages]
Name: "cn"; MessagesFile: "{#RepoRoot}\packaging\languages\ChineseSimplified.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#Stage}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\{#AppExeName}"
Name: "{group}\{cm:UninstallProgram,{#AppName}}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExeName}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent
