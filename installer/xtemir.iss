; Inno Setup script for xtemir. Built in CI:
;   ISCC.exe /DAppVersion=0.6.20 installer\xtemir.iss
; Installs for the current user only (no administrator rights needed).

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif

[Setup]
AppId={{6B0F7C5E-3A53-4B0E-9C3B-7A1B0C0F7A11}
AppName=xTemir
AppVersion={#AppVersion}
AppPublisher=xTemir
AppPublisherURL=https://github.com/Abdukosim/xTemir
AppSupportURL=https://github.com/Abdukosim/xTemir/issues
VersionInfoVersion={#AppVersion}
DefaultDirName={autopf}\xtemir
DefaultGroupName=xTemir
SetupIconFile=..\assets\icon.ico
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
OutputDir=..\dist
OutputBaseFilename=xtemir-{#AppVersion}-windows-x64-setup
Compression=lzma2
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
WizardStyle=modern
UninstallDisplayName=xTemir
UninstallDisplayIcon={app}\xtemir.exe
DisableProgramGroupPage=yes
LicenseFile=..\LICENSE
CloseApplications=yes

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; GroupDescription: "Shortcuts:"; Flags: unchecked

[Files]
Source: "..\target\release\xtemir.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\xtemir"; Filename: "{app}\xtemir.exe"
Name: "{autodesktop}\xtemir"; Filename: "{app}\xtemir.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\xtemir.exe"; Description: "Start xTemir"; Flags: nowait postinstall skipifsilent

; Sessions, passwords and settings live in the user's own folder and are kept
; when xTemir is uninstalled.
