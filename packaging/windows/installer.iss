; Installateur Windows d'Epicube Hub (Inno Setup).
; Installe pour l'utilisateur courant, sans droits administrateur : l'application peut
; ainsi se mettre à jour toute seule. Un double-clic installe puis lance Epicube Hub.

#define AppVersion GetEnv("APP_VERSION")

[Setup]
AppId={{B6F4E2C1-7A3D-4E59-9C1B-2F8D6A0E5C11}
AppName=Epicube Hub
AppVersion={#AppVersion}
AppPublisher=Epicube
AppPublisherURL=https://github.com/Louisdelez/epicube-hub
DefaultDirName={localappdata}\Programs\Epicube Hub
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; Aucune question : l'installation démarre tout de suite.
DisableWelcomePage=yes
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
DisableFinishedPage=yes
CloseApplications=yes
UninstallDisplayName=Epicube Hub
UninstallDisplayIcon={app}\epicube-hub.exe
OutputDir=..\..\dist
OutputBaseFilename=epicube-hub-windows-x86_64-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
SetupIconFile=..\icon\icon.ico

[Languages]
Name: "french"; MessagesFile: "compiler:Languages\French.isl"

[Files]
Source: "..\..\target\release\epicube-hub.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Epicube Hub"; Filename: "{app}\epicube-hub.exe"
Name: "{autodesktop}\Epicube Hub"; Filename: "{app}\epicube-hub.exe"

[Run]
Filename: "{app}\epicube-hub.exe"; Flags: nowait
