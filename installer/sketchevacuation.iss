; SketchEvacuation installer (Inno Setup 6). Built by .github/workflows/build.yml:
;   ISCC /DAppVersion=x.y.z installer\sketchevacuation.iss
; One file, installs for the current user, needs no administrator rights and nothing else on the PC.
#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
[Setup]
AppId={{6F2B8C1E-3D4A-4E57-9B0A-5E1C7A2D9F41}
AppName=SketchEvacuation
AppVersion={#AppVersion}
AppPublisher=AES (Artificial Engineering Solution)
DefaultDirName={localappdata}\Programs\AES\SketchEvacuation
DefaultGroupName=AES SketchEvacuation
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist-installer
OutputBaseFilename=SketchEvacuation-Setup-{#AppVersion}
SetupIconFile=..\assets\sketchevacuation.ico
UninstallDisplayIcon={app}\sketchevacuation.exe
UninstallDisplayName=SketchEvacuation {#AppVersion}
InfoBeforeFile=notice.txt
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Put a shortcut on the desktop"; Flags: unchecked

[Files]
Source: "..\target\release\sketchevacuation.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\release\sketchevacuation-cli.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "notice.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\SketchEvacuation"; Filename: "{app}\sketchevacuation.exe"
Name: "{group}\Uninstall SketchEvacuation"; Filename: "{uninstallexe}"
Name: "{userdesktop}\SketchEvacuation"; Filename: "{app}\sketchevacuation.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\sketchevacuation.exe"; Description: "Start SketchEvacuation"; Flags: nowait postinstall skipifsilent
