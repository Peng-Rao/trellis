; Inno Setup script for the Trellis installer. script/package.sh compiles it
; with /DAppVersion, /DSourceDir, /DOutputDir and /DOutputName.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif

[Setup]
AppId={{6F0B7E1C-8C1B-4E43-9B6D-6A1C1B2E4F11}
AppName=Trellis
AppVersion={#AppVersion}
AppVerName=Trellis {#AppVersion}
AppPublisher=Trellis
AppPublisherURL=https://github.com/Peng-Rao/trellis
AppSupportURL=https://github.com/Peng-Rao/trellis/issues
DefaultDirName={autopf}\Trellis
DefaultGroupName=Trellis
DisableProgramGroupPage=yes
OutputDir={#OutputDir}
OutputBaseFilename={#OutputName}
SetupIconFile={#SourcePath}\trellis.ico
UninstallDisplayIcon={app}\TrellisApp.exe
UninstallDisplayName=Trellis
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; Installs for everyone by default; lets a user without admin rights install
; just for themselves.
PrivilegesRequiredOverridesAllowed=dialog

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: recursesubdirs ignoreversion

[Icons]
Name: "{autoprograms}\Trellis"; Filename: "{app}\TrellisApp.exe"
Name: "{autodesktop}\Trellis"; Filename: "{app}\TrellisApp.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\TrellisApp.exe"; Description: "{cm:LaunchProgram,Trellis}"; Flags: nowait postinstall skipifsilent
