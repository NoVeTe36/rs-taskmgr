; Makes the setup program. Run build.ps1, which passes AppVersion, AppExe and OutDir.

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
vi.IsNewer=Máy đang có {#AppName} %1, mới hơn bản {#AppVersion} này. Muốn dùng bản cũ, hãy gỡ bản đang có trước.

[Tasks]
Name: "desktopicon"; Description: "{cm:DesktopIcon}"; Flags: unchecked

[Files]
Source: "{#AppExe}"; DestDir: "{app}"; DestName: "rs-taskmgr.exe"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\rs-taskmgr.exe"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\rs-taskmgr.exe"; Tasks: desktopicon

[Run]
; With the rights of the person, not those of the setup program.
Filename: "{app}\rs-taskmgr.exe"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent runasoriginaluser

[Code]
const
  UninstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{{#AppGuid}}_is1';

function InitializeSetup: Boolean;
var
  Installed: String;
  Old, New: Int64;
begin
  Result := True;
  if RegQueryStringValue(HKA, UninstallKey, 'DisplayVersion', Installed)
    and StrToVersion(Installed, Old) and StrToVersion('{#AppVersion}', New)
    and (ComparePackedVersion(New, Old) < 0) then
  begin
    SuppressibleMsgBox(FmtMessage(CustomMessage('IsNewer'), [Installed]), mbError, MB_OK, IDOK);
    Result := False;
  end;
end;

{ Windows lets nobody write to a program that is running. }
function IsRunning: Boolean;
var
  Path: String;
  Stream: TFileStream;
begin
  Result := False;
  Path := ExpandConstant('{app}\rs-taskmgr.exe');
  if FileExists(Path) then
    try
      Stream := TFileStream.Create(Path, fmOpenReadWrite or fmShareDenyNone);
      Stream.Free;
    except
      Result := True;
    end;
end;

{ Whether it is closed in the end. Without anybody to ask, the answer is no. }
function WaitUntilClosed: Boolean;
begin
  Result := True;
  while Result and IsRunning do
    Result := SuppressibleMsgBox(CustomMessage('StillRunning'), mbError, MB_RETRYCANCEL, IDCANCEL) = IDRETRY;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  if not WaitUntilClosed then
    Result := CustomMessage('StillRunning');
end;

function InitializeUninstall: Boolean;
begin
  Result := WaitUntilClosed;
end;
