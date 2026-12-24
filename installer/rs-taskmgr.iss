; Makes the setup program. Run build.ps1, which passes AppVersion, AppExe, Notices and OutDir.

#ifndef AppVersion
  #error Run build.ps1
#endif

#define AppName "rs-taskmgr"
#define AppGuid "B1D94A37-7C0D-4E8B-8F26-0A6C95E3D214"

[Setup]
; Never changes: by this, Windows and later versions know what is installed.
AppId={{{#AppGuid}}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher=Nguyen Viet Tung
VersionInfoVersion={#AppVersion}
VersionInfoDescription={#AppName} setup
; The program starts itself again as an administrator. Where every program of the person
; can write, one of them could put another file in its place and be given those rights.
PrivilegesRequired=admin
DefaultDirName={autopf}\{#AppName}
DisableDirPage=yes
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; Windows 11
MinVersion=10.0.22000
; The person closes the program, see below. Windows could end it in the middle of something.
CloseApplications=no
SetupIconFile=..\crates\tm-app\res\tm.ico
UninstallDisplayIcon={app}\rs-taskmgr.exe
UninstallDisplayName={#AppName}
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
OutputDir={#OutDir}
OutputBaseFilename={#AppName}-{#AppVersion}-setup
#ifdef Signed
SignTool=sign
SignedUninstaller=yes
#endif

[Languages]
Name: "vi"; MessagesFile: "Vietnamese.isl"

[CustomMessages]
vi.DesktopIcon=Tạo lối tắt trên Desktop
vi.StillRunning={#AppName} đang mở. Hãy đóng {#AppName}, rồi bấm Thử lại.
vi.WasRunning={#AppName} vẫn đang mở nên chưa có gì được thay đổi.
vi.IsElsewhere={#AppName} đã được cài ở %1. Muốn cài ở chỗ khác, hãy gỡ bản đó trước.
vi.IsNewer=Máy đang có {#AppName} %1, mới hơn bản {#AppVersion} này. Muốn dùng bản cũ, hãy gỡ bản đang có trước.

[Tasks]
Name: "desktopicon"; Description: "{cm:DesktopIcon}"; Flags: unchecked

[Files]
Source: "{#AppExe}"; DestDir: "{app}"; DestName: "rs-taskmgr.exe"; Flags: ignoreversion
Source: "{#Notices}"; DestDir: "{app}"; DestName: "THIRD-PARTY-NOTICES.html"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\rs-taskmgr.exe"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\rs-taskmgr.exe"; Tasks: desktopicon

[Run]
; With the rights of the person, not those of the setup program.
Filename: "{app}\rs-taskmgr.exe"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent runasoriginaluser

[Code]
const
  UninstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{{#AppGuid}}_is1';

{ Without this, a silent run would wait for an answer to a question nobody sees. }
function IsSilent: Boolean;
begin
  if IsUninstaller then
    Result := UninstallSilent
  else
    Result := WizardSilent;
end;

{ Windows lets nobody write to a program that is running. Others, such as a virus scanner,
  hold it only for a moment. }
function IsRunning(const Folder: String): Boolean;
var
  Path: String;
  Stream: TFileStream;
  Tries: Integer;
begin
  Path := AddBackslash(Folder) + 'rs-taskmgr.exe';
  Result := FileExists(Path);
  Tries := 0;
  while Result and (Tries < 5) do
  begin
    if Tries > 0 then
      Sleep(400);
    Tries := Tries + 1;
    try
      Stream := TFileStream.Create(Path, fmOpenReadWrite or fmShareDenyNone);
      Stream.Free;
      Result := False;
    except
    end;
  end;
end;

{ Whether the program is closed in the end. }
function WaitUntilClosed(const Folder: String): Boolean;
begin
  Result := not IsRunning(Folder);
  while not Result and not IsSilent do
  begin
    if MsgBox(CustomMessage('StillRunning'), mbError, MB_RETRYCANCEL) <> IDRETRY then
      Break;
    Result := not IsRunning(Folder);
  end;
end;

function Refuse(const Why: String): Boolean;
begin
  Log(Why);
  if not IsSilent then
    MsgBox(Why, mbError, MB_OK);
  Result := False;
end;

function InitializeSetup: Boolean;
var
  Version, Folder, Wanted: String;
  Old, New: Int64;
begin
  Result := True;
  if RegQueryStringValue(HKA, UninstallKey, 'DisplayVersion', Version)
    and StrToVersion(Version, Old) and StrToVersion('{#AppVersion}', New)
    and (ComparePackedVersion(New, Old) < 0) then
  begin
    Result := Refuse(FmtMessage(CustomMessage('IsNewer'), [Version]));
    Exit;
  end;
  if RegQueryStringValue(HKA, UninstallKey, 'Inno Setup: App Path', Folder) then
  begin
    Wanted := ExpandConstant('{param:DIR|}');
    if (Wanted <> '') and not SameText(RemoveBackslashUnlessRoot(Wanted), RemoveBackslashUnlessRoot(Folder)) then
      Result := Refuse(FmtMessage(CustomMessage('IsElsewhere'), [Folder]))
    else if IsSilent and IsRunning(Folder) then
      { Later, Setup itself would show a message, even when silent. }
      Result := Refuse(CustomMessage('WasRunning'));
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  if not WaitUntilClosed(ExpandConstant('{app}')) then
    Result := CustomMessage('WasRunning');
end;

function InitializeUninstall: Boolean;
begin
  Result := WaitUntilClosed(ExpandConstant('{app}'));
end;

{ It may have been started again while Windows asked whether to remove it. }
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if (CurUninstallStep = usUninstall) and not WaitUntilClosed(ExpandConstant('{app}')) then
    Abort;
end;
