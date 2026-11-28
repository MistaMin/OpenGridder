; Windows installer for the CLAP, LV2 and VST3 plug-ins. Built by the
; "OpenGridder Windows and Linux plug-ins" workflow:
;   iscc /DAppVersion=<version> /DSource=<dist\windows> package\windows\OpenGridder.iss
[Setup]
AppId={{6C1E5B1A-7B0B-4E0B-9B3C-0F6E0A3D5A21}
AppName=OpenGridder
AppVersion={#AppVersion}
AppPublisher=OpenGrid
DefaultDirName={commonpf64}\OpenGridder
DisableDirPage=yes
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=admin
MinVersion=10.0
LicenseFile={#Source}\LICENSE
OutputBaseFilename=OpenGridder-{#AppVersion}-windows-x64-setup
Compression=lzma2
SolidCompression=yes

[Files]
Source: "{#Source}\OpenGridder.vst3\*"; DestDir: "{commoncf64}\VST3\OpenGridder.vst3"; Flags: recursesubdirs ignoreversion
Source: "{#Source}\OpenGridder.clap"; DestDir: "{commoncf64}\CLAP"; Flags: ignoreversion
Source: "{#Source}\OpenGridder.lv2\*"; DestDir: "{commoncf64}\LV2\OpenGridder.lv2"; Flags: recursesubdirs ignoreversion
Source: "{#Source}\LICENSE"; DestDir: "{app}"
Source: "{#Source}\COPYING"; DestDir: "{app}"
Source: "{#Source}\THIRD_PARTY_LICENSES.md"; DestDir: "{app}"
Source: "{#Source}\Install.txt"; DestDir: "{app}"; Flags: isreadme
