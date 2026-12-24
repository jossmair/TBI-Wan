[Setup]
AppId={{BA48F2F9-31AA-455E-B1CE-4C17448076D9}
AppName=TBI-Wan
AppVersion=0.31.4
AppPublisher=JossTice
AppPublisherURL=https://jossmair.github.io/salle-des-boss/logiciels/tbi-wan/
DefaultDirName={localappdata}\Programs\TBI-Wan
DefaultGroupName=TBI-Wan
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.19041
OutputDir=.
OutputBaseFilename=TBI-Wan-0.31.4-Windows-x64-Setup
SetupIconFile=app.ico
UninstallDisplayIcon={app}\TBI-Wan.exe
UninstallDisplayName=TBI-Wan
DisableProgramGroupPage=yes
Compression=lzma2/normal
SolidCompression=yes
WizardStyle=modern
CloseApplications=no
RestartApplications=no
CreateUninstallRegKey=not IsSmokeTest
[Languages]
Name: "french"; MessagesFile: "compiler:Languages\French.isl"
[Tasks]
Name: "desktopicon"; Description: "Créer un raccourci sur le Bureau"; Flags: unchecked; Check: not IsSmokeTest
[Files]
Source: "payload\TBI-Wan.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "payload\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "payload\LISEZ-MOI.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "payload\CREDITS-CALCULATRICE.txt"; DestDir: "{app}"; Flags: ignoreversion
[Icons]
Name: "{userprograms}\TBI-Wan"; Filename: "{app}\TBI-Wan.exe"; WorkingDir: "{app}"; Check: not IsSmokeTest
Name: "{userdesktop}\TBI-Wan"; Filename: "{app}\TBI-Wan.exe"; WorkingDir: "{app}"; Tasks: desktopicon; Check: not IsSmokeTest
[Run]
Filename: "{app}\TBI-Wan.exe"; Description: "Ouvrir TBI-Wan"; Flags: nowait postinstall skipifsilent
[Code]
function IsSmokeTest: Boolean;
begin
  Result := ExpandConstant('{param:TESTINSTALL|0}') = '1';
end;