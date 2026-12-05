#define AppName "驿转"
#ifndef AppVersion
  #define AppVersion "0.0.1"
#endif
#ifndef PayloadDir
  #define PayloadDir "..\..\artifacts\payload"
#endif
#ifndef OutDir
  #define OutDir "..\..\artifacts\windows"
#endif
#ifndef IconPath
  #define IconPath "..\..\artifacts\payload\yizhuan.ico"
#endif
#ifndef RepoRoot
  #define RepoRoot "..\.."
#endif

[Setup]
AppId={{8F3C2A6E-5B4D-4E7A-9C1F-2D6B8A0E4C71}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=Yizhuan
AppPublisherURL=https://github.com/mtul0729/yizhuan
AppSupportURL=https://github.com/mtul0729/yizhuan/issues
AppUpdatesURL=https://github.com/mtul0729/yizhuan/releases
DefaultDirName={localappdata}\Programs\Yizhuan
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir={#OutDir}
OutputBaseFilename=yizhuan-{#AppVersion}-x64-setup
SetupIconFile={#IconPath}
UninstallDisplayIcon={app}\yizhuan.ico
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
LicenseFile={#RepoRoot}\LICENSE
ShowLanguageDialog=no

#ifdef HasChinese
[Languages]
Name: "chinesesimplified"; MessagesFile: "compiler:Languages\ChineseSimplified.isl"
#endif

[Tasks]
Name: "desktopicon"; Description: "创建桌面快捷方式"; GroupDescription: "附加任务："; Flags: unchecked

[Files]
Source: "{#PayloadDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\yizhuan-launcher.exe"; IconFilename: "{app}\yizhuan.ico"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\yizhuan-launcher.exe"; IconFilename: "{app}\yizhuan.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\yizhuan-launcher.exe"; Description: "启动 {#AppName}"; Flags: nowait postinstall skipifsilent
