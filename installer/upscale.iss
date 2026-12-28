#ifndef MyAppVersion
  #define MyAppVersion "0.1.0"
#endif

[Setup]
AppId={{8E6F09B4-3C7A-4D2F-9A1B-1C9482F7A102}
AppName=Upscale
AppVersion={#MyAppVersion}
AppPublisher=Upscale
DefaultDirName={localappdata}\Programs\Upscale
DefaultGroupName=Upscale
AllowNoIcons=yes
PrivilegesRequired=lowest
OutputDir=..\dist
OutputBaseFilename=Upscale-Setup-v{#MyAppVersion}
SetupIconFile=upscale.ico
UninstallDisplayIcon={app}\upscale.exe
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"
Name: "autostart"; Description: "Launch Upscale automatically when Windows starts"; GroupDescription: "Startup:"

[Files]
Source: "..\dist\Upscale\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\Upscale"; Filename: "{app}\upscale.exe"; IconFilename: "{app}\upscale.exe"
Name: "{group}\{cm:UninstallProgram,Upscale}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\Upscale"; Filename: "{app}\upscale.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Upscale"; ValueData: """{app}\upscale.exe"" --minimized"; Flags: uninsdeletevalue; Tasks: autostart

[Run]
Filename: "{app}\upscale.exe"; Description: "{cm:LaunchProgram,Upscale}"; Flags: nowait postinstall skipifsilent
