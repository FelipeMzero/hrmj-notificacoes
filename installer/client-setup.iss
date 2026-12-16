#ifndef AppVersion
  #define AppVersion "0.0.1"
#endif
#ifndef BinDir
  #define BinDir "..\target\release"
#endif

[Setup]
AppId={{9E5A73D2-5C3B-4E9C-8A2F-2B3C4D5E6F02}
AppName=HRMJ Notificações - Estação Cliente
AppVersion={#AppVersion}
AppPublisher=HRMJ / IMS TI
DefaultDirName={autopf}\HRMJ\NotificacoesCliente
DefaultGroupName=HRMJ Notificações Cliente
OutputDir=output
OutputBaseFilename=HRMJ-Notificacoes-Cliente-Setup-v{#AppVersion}
SetupIconFile=..\assets\app.ico
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
PrivilegesRequired=admin
CloseApplications=force

[Languages]
Name: "brazilianportuguese"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"

[Files]
Source: "{#BinDir}\client-agent.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\client-config.toml"; DestDir: "{app}"; Flags: onlyifdoesntexist

[Icons]
Name: "{group}\Agente de Notificações HRMJ"; Filename: "{app}\client-agent.exe"

[Registry]
Root: HKLM; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "HRMJNotificacoesCliente"; ValueData: """{app}\client-agent.exe"""; Flags: uninsdeletevalue

[Run]
Filename: "{app}\client-agent.exe"; Description: "Iniciar Agente de Notificações em segundo plano"; Flags: nowait postinstall skipifsilent
