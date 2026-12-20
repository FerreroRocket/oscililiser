; Inno Setup script for the oscililiser installer (built by .github/workflows/release.yml).
; Per-user install (no admin needed), Start menu + optional desktop shortcut, uninstaller.
#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\dist\oscililiser"
#endif

[Setup]
AppId={{6C1B7F0E-3A52-4E4B-9C55-0A5C11F1E5A1}
AppName=oscililiser
AppVersion={#AppVersion}
AppPublisher=FerreroRocket
AppPublisherURL=https://github.com/FerreroRocket/oscililiser
DefaultDirName={localappdata}\Programs\oscililiser
DefaultGroupName=oscililiser
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir=..\dist
OutputBaseFilename=oscililiser-{#AppVersion}-setup
Compression=lzma2
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
UninstallDisplayIcon={app}\oscililiser.exe
WizardStyle=classic

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Shortcuts:"

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{group}\oscililiser"; Filename: "{app}\oscililiser.exe"
Name: "{group}\Uninstall oscililiser"; Filename: "{uninstallexe}"
Name: "{autodesktop}\oscililiser"; Filename: "{app}\oscililiser.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\oscililiser.exe"; Description: "Launch oscililiser"; Flags: nowait postinstall skipifsilent
