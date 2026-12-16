#ifndef AppVersion
  #define AppVersion "0.0.1"
#endif
#ifndef BinDir
  #define BinDir "..\target\release"
#endif

[Setup]
AppId={{8D4F62C1-4B2A-4D8B-9F1E-1A2B3C4D5E01}
AppName=HRMJ Notificações - Estação Admin
AppVersion={#AppVersion}
AppPublisher=HRMJ / IMS TI
DefaultDirName={autopf}\HRMJ\NotificacoesAdmin
DefaultGroupName=HRMJ Notificações Admin
OutputDir=output
OutputBaseFilename=HRMJ-Notificacoes-Admin-Setup-v{#AppVersion}
SetupIconFile=..\assets\app.ico
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
PrivilegesRequired=admin
CloseApplications=force

[Languages]
Name: "brazilianportuguese"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "{#BinDir}\admin-panel.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\config.example.toml"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\config.example.toml"; DestDir: "{app}"; DestName: "config.toml"; Flags: onlyifdoesntexist

[Icons]
Name: "{group}\Central de Notificações Admin"; Filename: "{app}\admin-panel.exe"
Name: "{autodesktop}\Central de Notificações Admin"; Filename: "{app}\admin-panel.exe"; Tasks: desktopicon

[Run]
Filename: "netsh"; Parameters: "advfirewall firewall add rule name=""HRMJ Notificacoes Admin TCP 8080"" dir=in action=allow protocol=TCP localport=8080"; Flags: runhidden
Filename: "netsh"; Parameters: "advfirewall firewall add rule name=""HRMJ Notificacoes Admin UDP 8081"" dir=in action=allow protocol=UDP localport=8081"; Flags: runhidden
Filename: "{app}\admin-panel.exe"; Description: "Iniciar Central de Notificações Admin"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "netsh"; Parameters: "advfirewall firewall delete rule name=""HRMJ Notificacoes Admin TCP 8080"""; Flags: runhidden
Filename: "netsh"; Parameters: "advfirewall firewall delete rule name=""HRMJ Notificacoes Admin UDP 8081"""; Flags: runhidden
