; WinYtdlp Inno Setup 6.6+ Script
; Local usage:  ISCC.exe /DAppVersion=0.1.0 installer\WinYtdlp.iss
; Optional bundle: ISCC.exe /DAppVersion=0.1.0 /DBundleDir=..\bundle installer\WinYtdlp.iss

#ifndef AppName
  #define AppName "WinYtdlp"
#endif

#ifndef AppVersion
  #define AppVersion "0.2.0"
#endif

#ifndef AppPublisher
  #define AppPublisher "WinYtdlp Contributors"
#endif

#ifndef AppExeName
  #define AppExeName "win-ytdlp.exe"
#endif

#ifndef ExePath
  #define ExePath "..\target\release\win-ytdlp.exe"
#endif

#ifndef OutputDir
  #define OutputDir "..\dist"
#endif

[Setup]
AppId={{8E4C7A2B-5F91-4D83-9A12-7B6E3C4D1F09}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppPublisher}
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
AllowNoIcons=yes
LicenseFile=..\LICENSE
OutputDir={#OutputDir}
OutputBaseFilename={#AppName}-Setup-{#AppVersion}-windows-x64
SetupIconFile=..\assets\app.ico
UninstallDisplayIcon={app}\{#AppExeName}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=commandline
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
ChangesEnvironment=yes
DisableProgramGroupPage=yes
AppMutex=WinYtdlp_SingleInstance_Mutex_v1
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "chinesesimplified"; MessagesFile: ".\ChineseSimplified.isl"
Name: "chinesetraditional"; MessagesFile: ".\ChineseTraditional.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "japanese"; MessagesFile: "compiler:Languages\Japanese.isl"
Name: "korean"; MessagesFile: "compiler:Languages\Korean.isl"

[CustomMessages]
chinesesimplified.TaskAddToPath=将安装目录添加到 PATH 环境变量（可在任意终端直接运行 win-ytdlp 命令）
chinesetraditional.TaskAddToPath=將安裝目錄新增至 PATH 環境變數（可在任意終端機直接執行 win-ytdlp 命令）
english.TaskAddToPath=Add install directory to PATH (enables win-ytdlp CLI in any terminal)
japanese.TaskAddToPath=インストール先フォルダを PATH 環境変数に追加する（任意のターミナルから win-ytdlp を実行可能）
korean.TaskAddToPath=설치 디렉터리를 PATH 환경 변수에 추가 (어느 터미널에서나 win-ytdlp 실행 가능)
chinesesimplified.CleanUserDataPrompt=是否同时删除用户配置、下载历史数据库（history.db）及托管的 yt-dlp/ffmpeg 内核？%n%n路径：%LOCALAPPDATA%\WinYtdlp
chinesetraditional.CleanUserDataPrompt=是否同時刪除使用者設定、下載歷史資料庫（history.db）及託管的 yt-dlp/ffmpeg 核心？%n%n路徑：%LOCALAPPDATA%\WinYtdlp
english.CleanUserDataPrompt=Do you also want to remove user configuration, download history (history.db), and managed yt-dlp/ffmpeg binaries?%n%nPath: %LOCALAPPDATA%\WinYtdlp
japanese.CleanUserDataPrompt=ユーザー設定、ダウンロード履歴データベース（history.db）、および管理された yt-dlp/ffmpeg バイナリも削除しますか？%n%nパス：%LOCALAPPDATA%\WinYtdlp
korean.CleanUserDataPrompt=사용자 설정, 다운로드 기록 데이터베이스(history.db) 및 관리되는 yt-dlp/ffmpeg 바이너리도 함께 삭제하시겠습니까?%n%n경로: %LOCALAPPDATA%\WinYtdlp

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"
Name: "addtopath"; Description: "{cm:TaskAddToPath}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#ExePath}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
#ifdef BundleDir
Source: "{#BundleDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
#endif

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExeName}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(AppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent

[Code]
function GetEnvRootKey: Integer;
begin
  if IsAdminInstallMode then
    Result := HKEY_LOCAL_MACHINE
  else
    Result := HKEY_CURRENT_USER;
end;

function GetEnvSubKey: string;
begin
  if IsAdminInstallMode then
    Result := 'SYSTEM\CurrentControlSet\Control\Session Manager\Environment'
  else
    Result := 'Environment';
end;

procedure AddDirToPath(const Dir: string);
var
  RootKey: Integer;
  SubKey, Paths, NormalizedDir, NormalizedPaths: string;
begin
  RootKey := GetEnvRootKey;
  SubKey := GetEnvSubKey;
  if not RegQueryStringValue(RootKey, SubKey, 'Path', Paths) then
    Paths := '';

  NormalizedDir := ';' + Lowercase(RemoveBackslashUnlessRoot(Dir)) + ';';
  NormalizedPaths := ';' + Lowercase(Paths) + ';';
  if Pos(NormalizedDir, NormalizedPaths) > 0 then
    Exit;

  if (Paths <> '') and (Copy(Paths, Length(Paths), 1) <> ';') then
    Paths := Paths + ';';
  Paths := Paths + Dir;

  RegWriteExpandStringValue(RootKey, SubKey, 'Path', Paths);
end;

procedure RemoveDirFromPath(const Dir: string);
var
  RootKey: Integer;
  SubKey, Paths, Target, NewPaths, Segment: string;
  P: Integer;
begin
  RootKey := GetEnvRootKey;
  SubKey := GetEnvSubKey;
  if not RegQueryStringValue(RootKey, SubKey, 'Path', Paths) then
    Exit;

  Target := Lowercase(RemoveBackslashUnlessRoot(Dir));
  NewPaths := '';
  while Paths <> '' do
  begin
    P := Pos(';', Paths);
    if P > 0 then
    begin
      Segment := Copy(Paths, 1, P - 1);
      Delete(Paths, 1, P);
    end
    else
    begin
      Segment := Paths;
      Paths := '';
    end;

    if (Segment <> '') and (Lowercase(RemoveBackslashUnlessRoot(Segment)) <> Target) then
    begin
      if NewPaths <> '' then
        NewPaths := NewPaths + ';';
      NewPaths := NewPaths + Segment;
    end;
  end;

  RegWriteExpandStringValue(RootKey, SubKey, 'Path', NewPaths);
end;

procedure WriteInitialAppLanguage;
var
  DataDir, ConfigPath, LangVariant: string;
begin
  DataDir := ExpandConstant('{localappdata}\WinYtdlp');
  ConfigPath := DataDir + '\config.json';
  if FileExists(ConfigPath) then
    Exit;

  case ActiveLanguage of
    'chinesesimplified': LangVariant := 'ZhCn';
    'chinesetraditional': LangVariant := 'ZhTw';
    'japanese': LangVariant := 'Ja';
    'korean': LangVariant := 'Ko';
  else
    LangVariant := 'En';
  end;

  if ForceDirectories(DataDir) then
    SaveStringToFile(ConfigPath, '{'#13#10'  "language": "' + LangVariant + '"'#13#10'}'#13#10, False);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
  begin
    WriteInitialAppLanguage;
    if WizardIsTaskSelected('addtopath') then
      AddDirToPath(ExpandConstant('{app}'));
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  DataDir: string;
begin
  if CurUninstallStep = usUninstall then
  begin
    RemoveDirFromPath(ExpandConstant('{app}'));
  end
  else if CurUninstallStep = usPostUninstall then
  begin
    DataDir := ExpandConstant('{localappdata}\WinYtdlp');
    if DirExists(DataDir) and (not UninstallSilent) then
    begin
      if MsgBox(CustomMessage('CleanUserDataPrompt'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
        DelTree(DataDir, True, True, True);
    end;
  end;
end;
