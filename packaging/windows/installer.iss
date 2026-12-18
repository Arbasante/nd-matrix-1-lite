; Makes the Windows installer: the program, and its VST3 and CLAP plugins where every DAW looks.
; ISCC /DVersion=0.2.1 packaging\windows\installer.iss
#ifndef Version
  #error Pass the version: /DVersion=x.y.z
#endif
#define Title "ND Matrix 1 Lite"
#define Root SourcePath + "..\.."
#ifndef Built
  #define Built Root + "\target\release"
#endif

[Setup]
; Stays the same for ever: an update replaces the version before.
AppId={{6E0C6F0E-6C7B-4B7C-9D55-4E444D314C54}
AppName={#Title}
AppVersion={#Version}
AppPublisher=ND Matrix Contributors
DefaultDirName={autopf}\{#Title}
DefaultGroupName={#Title}
DisableProgramGroupPage=yes
LicenseFile={#Root}\LICENSE
OutputDir={#Root}\dist
OutputBaseFilename=ND-Matrix-1-Lite-{#Version}-Windows-Setup
UninstallDisplayIcon={app}\nd-matrix-1-lite.exe
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=admin
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
es.App=Programa (para tocar sin DAW)
en.App=Program (to play without a DAW)
es.Vst3=Plugin VST3 (REAPER, Cubase, Ableton Live, FL Studio...)
en.Vst3=VST3 plugin (REAPER, Cubase, Ableton Live, FL Studio...)
es.Clap=Plugin CLAP (REAPER, Bitwig, FL Studio...)
en.Clap=CLAP plugin (REAPER, Bitwig, FL Studio...)

[Types]
Name: "full"; Description: "{code:FullName}"
Name: "custom"; Description: "{code:CustomName}"; Flags: iscustom

[Components]
Name: "app"; Description: "{cm:App}"; Types: full custom
Name: "vst3"; Description: "{cm:Vst3}"; Types: full
Name: "clap"; Description: "{cm:Clap}"; Types: full

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Components: app

[Files]
Source: "{#Built}\nd-matrix-1-lite.exe"; DestDir: "{app}"; Components: app; Flags: ignoreversion
Source: "{#Root}\herramientas\*"; DestDir: "{app}\herramientas"; Flags: ignoreversion
Source: "{#Root}\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\ADDITIONAL-PERMISSIONS.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\TRADEMARKS.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\THIRD_PARTY_LICENSES.html"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#Built}\nd_matrix_1_lite_plugin.dll"; DestDir: "{commoncf64}\VST3\{#Title}.vst3\Contents\x86_64-win"; DestName: "{#Title}.vst3"; Components: vst3; Flags: ignoreversion
Source: "{#Built}\nd_matrix_1_lite_plugin.dll"; DestDir: "{commoncf64}\CLAP"; DestName: "{#Title}.clap"; Components: clap; Flags: ignoreversion

[Icons]
Name: "{group}\{#Title}"; Filename: "{app}\nd-matrix-1-lite.exe"; Components: app
Name: "{autodesktop}\{#Title}"; Filename: "{app}\nd-matrix-1-lite.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\nd-matrix-1-lite.exe"; Description: "{cm:LaunchProgram,{#Title}}"; Components: app; Flags: nowait postinstall skipifsilent

[UninstallDelete]
Type: dirifempty; Name: "{commoncf64}\VST3\{#Title}.vst3\Contents\x86_64-win"
Type: dirifempty; Name: "{commoncf64}\VST3\{#Title}.vst3\Contents"
Type: dirifempty; Name: "{commoncf64}\VST3\{#Title}.vst3"

[Code]
function FullName(Param: String): String;
begin
  if ActiveLanguage = 'es' then Result := 'Todo' else Result := 'Everything';
end;

function CustomName(Param: String): String;
begin
  if ActiveLanguage = 'es' then Result := 'Elegir' else Result := 'Choose';
end;
