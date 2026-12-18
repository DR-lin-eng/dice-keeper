#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif

[Setup]
AppId={{8A79E31B-3719-49F7-B218-4D332996E6A1}
AppName=Dice Keeper
AppVersion={#AppVersion}
AppPublisher=Dice Keeper
DefaultDirName={autopf}\DiceKeeper
DefaultGroupName=Dice Keeper
OutputDir=..\dist
OutputBaseFilename=DiceKeeper-Setup-{#AppVersion}-x64
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=admin
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
UninstallDisplayName=Dice Keeper
CloseApplications=yes

[Dirs]
Name: "{commonappdata}\DiceKeeper"; Permissions: admins-full system-full

[Files]
Source: "..\target\release\dice-server.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\frontend\dist\*"; DestDir: "{app}\web"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "install-service.ps1"; DestDir: "{app}\scripts"; Flags: ignoreversion
Source: "uninstall-service.ps1"; DestDir: "{app}\scripts"; Flags: ignoreversion
Source: "vendor\postgresql-installer.exe"; DestDir: "{app}\prerequisites"; Flags: ignoreversion deleteafterinstall
Source: "vendor\WinSW-x64.exe"; DestDir: "{app}\prerequisites"; Flags: ignoreversion

[Icons]
Name: "{group}\Open Dice Keeper"; Filename: "http://127.0.0.1:8080"
Name: "{commondesktop}\Dice Keeper"; Filename: "http://127.0.0.1:8080"; Tasks: desktopicon

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Shortcuts:"; Flags: checkedonce

[Run]
Filename: "powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\scripts\install-service.ps1"" -InstallDir ""{app}"" -DataDir ""{commonappdata}\DiceKeeper"""; Flags: runhidden waituntilterminated

[UninstallRun]
Filename: "powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\scripts\uninstall-service.ps1"" -DataDir ""{commonappdata}\DiceKeeper"""; Flags: runhidden waituntilterminated

[UninstallDelete]
Type: filesandordirs; Name: "{app}"
