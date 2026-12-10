; XConversion — Instalador Nativo do Windows (Inno Setup 6)
; Compilar: ISCC.exe packaging\windows\XConversion.iss

#ifndef AppVersion
  #define AppVersion "0.2.0"
#endif

#ifndef BinDir
  #define BinDir "..\..\target\release"
#endif

#ifndef OutDir
  #define OutDir "..\..\dist"
#endif

[Setup]
AppId={{6D3C9F4B-2E5A-4F8A-9B12-7A4D8E1C9021}
AppName=XConversion
AppVersion={#AppVersion}
AppVerName=XConversion {#AppVersion}
AppPublisher=XConversion
AppPublisherURL=https://github.com/Nadizin/XConversion
AppSupportURL=https://github.com/Nadizin/XConversion/issues
DefaultDirName={autopf}\XConversion
DefaultGroupName=XConversion
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#OutDir}
OutputBaseFilename=XConversion-Setup-{#AppVersion}
SetupIconFile=..\assets\xconversion.ico
UninstallDisplayIcon={app}\xconversion.exe
UninstallDisplayName=XConversion
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "brazilianportuguese"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
brazilianportuguese.ContextMenuTask=Integrar ao menu de contexto (Botao Direito do Windows)
english.ContextMenuTask=Add XConversion to Windows right-click context menu
brazilianportuguese.LaunchApp=Abrir o XConversion
english.LaunchApp=Launch XConversion
brazilianportuguese.RegisteringMenu=Registrando menu de contexto do Windows...
english.RegisteringMenu=Registering Windows context menu...

[Tasks]
Name: "contextmenu"; Description: "{cm:ContextMenuTask}"; GroupDescription: "{cm:AdditionalIcons}"
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#BinDir}\xconversion.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BinDir}\xconversion-cli.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BinDir}\xconversion_shell.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "AppxManifest.xml"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\assets\StoreLogo.png"; DestDir: "{app}\Assets"; Flags: ignoreversion
Source: "..\assets\Square44x44Logo.png"; DestDir: "{app}\Assets"; Flags: ignoreversion
Source: "..\assets\Square150x150Logo.png"; DestDir: "{app}\Assets"; Flags: ignoreversion
Source: "..\..\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\XConversion"; Filename: "{app}\xconversion.exe"; IconFilename: "{app}\xconversion.exe"
Name: "{autodesktop}\XConversion"; Filename: "{app}\xconversion.exe"; IconFilename: "{app}\xconversion.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\xconversion-cli.exe"; Parameters: "install-menu --exe ""{app}\xconversion.exe"""; StatusMsg: "{cm:RegisteringMenu}"; Flags: runhidden waituntilterminated; Tasks: contextmenu
Filename: "{app}\xconversion.exe"; Description: "{cm:LaunchApp}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{app}\xconversion-cli.exe"; Parameters: "uninstall-menu"; Flags: runhidden waituntilterminated; RunOnceId: "XConversionUninstallMenu"
