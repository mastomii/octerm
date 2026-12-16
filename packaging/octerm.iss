; Windows installer for Octerm, built with Inno Setup 6 (https://jrsoftware.org/isinfo.php).
; Normally run through packaging\package.ps1, which passes the version and paths:
;   ISCC.exe /DAppVersion=0.2.0 /DExe=..\target\release\octerm.exe /DOutDir=..\dist packaging\octerm.iss

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef Exe
  #define Exe "..\target\release\octerm.exe"
#endif
#ifndef OutDir
  #define OutDir "..\dist"
#endif

[Setup]
; Never change AppId: Windows uses it to recognise upgrades of the same app.
AppId={{6B0F3C52-8E1D-4C7A-9F2B-3D5E7A91C4E8}
AppName=Octerm
AppVersion={#AppVersion}
AppVerName=Octerm {#AppVersion}
AppPublisher=mastomii
AppPublisherURL=https://github.com/mastomii/octerm
AppSupportURL=https://github.com/mastomii/octerm/issues
AppUpdatesURL=https://github.com/mastomii/octerm/releases
DefaultDirName={autopf}\Octerm
DefaultGroupName=Octerm
DisableProgramGroupPage=yes
; Per-user by default (no admin prompt); the user may choose an all-users install instead.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
LicenseFile=..\LICENSE
SetupIconFile=..\assets\octerm.ico
UninstallDisplayIcon={app}\Octerm.exe
UninstallDisplayName=Octerm
OutputDir={#OutDir}
OutputBaseFilename=octerm-{#AppVersion}-setup
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; GroupDescription: "Shortcuts:"; Flags: unchecked

[Files]
Source: "{#Exe}"; DestDir: "{app}"; DestName: "Octerm.exe"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\assets\fonts\LICENSES.txt"; DestDir: "{app}"; DestName: "FONT-LICENSES.txt"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Octerm"; Filename: "{app}\Octerm.exe"
Name: "{autodesktop}\Octerm"; Filename: "{app}\Octerm.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\Octerm.exe"; Description: "Launch Octerm"; Flags: nowait postinstall skipifsilent
