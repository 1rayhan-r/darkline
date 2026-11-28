; Per-user Windows installer for the app and its CLI, as Hex's packaging/windows/hex.iss: no
; administrator, nothing outside the user's profile, and an Apps & Features entry to uninstall it.
;
;   %APPDATA%\<lower>\<lower>-desktop.exe   the app
;   %APPDATA%\<lower>\dxcompiler.dll        its DX12 shader compiler (DXC)
;   %APPDATA%\<lower>\bin\<cli>.exe          the CLI, with bin on the user's PATH
;   %APPDATA%\<lower>\ocr-models             text recognition's models, when asked (31 MB, downloaded)
;   Start Menu\Programs\<Name>.lnk
;   HKCU\Software\Classes                    "Open with" for PDF files
;   HKCU\Software\RegisteredApplications     listed in Windows' Default apps; chosen there only
;                                            when asked (Windows lets only the user set a default)
;
; Both options are off unless asked: the wizard's tasks, or setup.exe /TASKS="ocrmodels,defaultpdf".
;
; Settings and the saved session stay on uninstall. There is no updater yet: a newer installer
; installs over this one.
;
; Compile with scripts/build-windows-installer.ps1, which passes the names from
; apps/desktop/src/brand.rs and apps/cli/Cargo.toml:
;   /DAppVersion=0.1.0 /DArch=x64|arm64 /DAppName=<Name> /DBundleId=<BUNDLE_ID> /DCliName=<cli>
;   /DAppFile=<app exe> /DAppExe=<its file name> /DCliFile=<cli exe> /DDxcFile=<dxcompiler.dll>
;   /DOcrDetOnnx=<sha256> /DOcrDetYml=<sha256> /DOcrRecOnnx=<sha256> /DOcrRecYml=<sha256>
;   /DOutputDir=<dir>

#ifndef AppVersion
  #error Pass /DAppVersion=<version>
#endif
#ifndef AppName
  #error Pass /DAppName, /DBundleId, /DCliName, /DAppFile, /DAppExe and /DCliFile
#endif
#ifndef DxcFile
  #error Pass /DDxcFile=<dxcompiler.dll>
#endif
#ifndef OcrRecYml
  #error Pass the models' checksums, /DOcrDetOnnx, /DOcrDetYml, /DOcrRecOnnx and /DOcrRecYml
#endif
#ifndef OutputDir
  #define OutputDir "."
#endif
#define Lower LowerCase(AppName)

#if Arch == "x64"
  #define AllowedArchitectures "x64os"
#elif Arch == "arm64"
  #define AllowedArchitectures "arm64"
#else
  #error Arch must be x64 or arm64
#endif

[Setup]
; Keep this AppId forever: it names the Apps & Features entry that a newer installer replaces.
AppId={{EBB2B12B-615F-4779-972C-88D9625E4257}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
PrivilegesRequired=lowest
ArchitecturesAllowed={#AllowedArchitectures}
ArchitecturesInstallIn64BitMode={#AllowedArchitectures}
DefaultDirName={userappdata}\{#Lower}
DisableDirPage=yes
UsePreviousAppDir=no
DisableProgramGroupPage=yes
DisableReadyPage=yes
DisableWelcomePage=yes
UninstallDisplayName={#AppName}
UninstallDisplayIcon={app}\{#AppExe}
SetupIconFile=..\..\apps\desktop\assets\icon\icon.ico
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
OutputDir={#OutputDir}
OutputBaseFilename={#CliName}-setup-{#AppVersion}-windows-{#Arch}
CloseApplications=yes
RestartApplications=no
; Adding or removing bin on PATH reaches new terminals without signing out.
ChangesEnvironment=yes
MinVersion=10.0

[Files]
Source: "{#AppFile}"; DestDir: "{app}"; DestName: "{#AppExe}"; Flags: ignoreversion
Source: "{#CliFile}"; DestDir: "{app}\bin"; DestName: "{#CliName}.exe"; Flags: ignoreversion
; DX12's shader compiler, loaded from beside the app only (Rune's Gpu::dx12_compiler).
Source: "{#DxcFile}"; DestDir: "{app}"; Flags: ignoreversion
; Text recognition's models (PP-OCRv6 small), downloaded and checked by PrepareToInstall.
Source: "{tmp}\ocr-det.onnx"; DestDir: "{app}\ocr-models\PP-OCRv6_small_det"; DestName: "inference.onnx"; Tasks: ocrmodels; Flags: external ignoreversion
Source: "{tmp}\ocr-det.yml"; DestDir: "{app}\ocr-models\PP-OCRv6_small_det"; DestName: "inference.yml"; Tasks: ocrmodels; Flags: external ignoreversion
Source: "{tmp}\ocr-rec.onnx"; DestDir: "{app}\ocr-models\PP-OCRv6_small_rec"; DestName: "inference.onnx"; Tasks: ocrmodels; Flags: external ignoreversion
Source: "{tmp}\ocr-rec.yml"; DestDir: "{app}\ocr-models\PP-OCRv6_small_rec"; DestName: "inference.yml"; Tasks: ocrmodels; Flags: external ignoreversion

[Tasks]
Name: "ocrmodels"; Description: "Text recognition for scanned documents: download its models (PP-OCR, 31 MB)"; Flags: unchecked
Name: "defaultpdf"; Description: "Choose {#AppName} for PDF files in Windows' Default apps"; Flags: unchecked

[Icons]
Name: "{userprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"; WorkingDir: "{app}"

[Registry]
; Offered in "Open with" for PDF files, as the macOS bundle and the Linux desktop entry are;
; never made the default.
Root: HKCU; Subkey: "Software\Classes\{#BundleId}.pdf"; ValueType: string; ValueData: "PDF document"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\{#BundleId}.pdf\DefaultIcon"; ValueType: string; ValueData: """{app}\{#AppExe}"",0"
Root: HKCU; Subkey: "Software\Classes\{#BundleId}.pdf\shell\open\command"; ValueType: string; ValueData: """{app}\{#AppExe}"" ""%1"""
Root: HKCU; Subkey: "Software\Classes\.pdf\OpenWithProgids"; ValueType: string; ValueName: "{#BundleId}.pdf"; ValueData: ""; Flags: uninsdeletevalue
; Its capabilities, so Windows' Default apps lists it for PDF files.
Root: HKCU; Subkey: "Software\{#BundleId}\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "{#AppName}"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\{#BundleId}\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "PDF reader"
Root: HKCU; Subkey: "Software\{#BundleId}\Capabilities\FileAssociations"; ValueType: string; ValueName: ".pdf"; ValueData: "{#BundleId}.pdf"
Root: HKCU; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "{#AppName}"; ValueData: "Software\{#BundleId}\Capabilities"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\{#BundleId}"; Flags: uninsdeletekeyifempty

[Run]
Filename: "{app}\{#AppExe}"; Description: "Open {#AppName}"; Flags: postinstall nowait skipifsilent
; The default stays the user's choice: Default apps opens at this app, for them to choose it.
Filename: "ms-settings:defaultapps?registeredAppUser={#AppName}"; Tasks: defaultpdf; Flags: shellexec nowait

[UninstallDelete]
Type: filesandordirs; Name: "{app}\bin"
Type: filesandordirs; Name: "{app}\ocr-models"

[Code]
{ Path's entries compared case-insensitively, ignoring a trailing backslash (Hex's). }
function NormalPath(Path: String): String;
begin
  Result := ';' + AnsiLowercase(Path) + ';';
  StringChangeEx(Result, '\;', ';', True);
end;

function PathHas(Path, Folder: String): Boolean;
begin
  Result := Pos(';' + AnsiLowercase(Folder) + ';', NormalPath(Path)) > 0;
end;

{ Puts bin, where the CLI lives, on the user's PATH. }
procedure AddBinToPath();
var
  Path, Bin: String;
begin
  Bin := ExpandConstant('{app}\bin');
  if not RegQueryStringValue(HKCU, 'Environment', 'Path', Path) then
    Path := '';
  if PathHas(Path, Bin) then
    exit;
  if (Path <> '') and (Copy(Path, Length(Path), 1) <> ';') then
    Path := Path + ';';
  RegWriteExpandStringValue(HKCU, 'Environment', 'Path', Path + Bin);
end;

procedure RemoveBinFromPath();
var
  Path, Bin, Entry, Kept: String;
  At: Integer;
begin
  Bin := ExpandConstant('{app}\bin');
  if not RegQueryStringValue(HKCU, 'Environment', 'Path', Path) then
    exit;
  if not PathHas(Path, Bin) then
    exit;
  { Rebuilt without the entry; the comparison form loses the original case. }
  Path := Path + ';';
  Kept := '';
  while Path <> '' do
  begin
    At := Pos(';', Path);
    Entry := Copy(Path, 1, At - 1);
    Delete(Path, 1, At);
    if (Entry <> '') and not PathHas(Entry, Bin) then
    begin
      if Kept <> '' then
        Kept := Kept + ';';
      Kept := Kept + Entry;
    end;
  end;
  RegWriteExpandStringValue(HKCU, 'Environment', 'Path', Kept);
end;

{ The models from PaddlePaddle's ONNX exports, each checked against the checksum
  crates/ocr/scripts/fetch-models.sh pins, before anything is installed. }
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Base: String;
begin
  Result := '';
  if not WizardIsTaskSelected('ocrmodels') then
    exit;
  Base := 'https://huggingface.co/PaddlePaddle/';
  try
    DownloadTemporaryFile(Base + 'PP-OCRv6_small_det_onnx/resolve/main/inference.onnx', 'ocr-det.onnx', '{#OcrDetOnnx}', nil);
    DownloadTemporaryFile(Base + 'PP-OCRv6_small_det_onnx/resolve/main/inference.yml', 'ocr-det.yml', '{#OcrDetYml}', nil);
    DownloadTemporaryFile(Base + 'PP-OCRv6_small_rec_onnx/resolve/main/inference.onnx', 'ocr-rec.onnx', '{#OcrRecOnnx}', nil);
    DownloadTemporaryFile(Base + 'PP-OCRv6_small_rec_onnx/resolve/main/inference.yml', 'ocr-rec.yml', '{#OcrRecYml}', nil);
  except
    Result := 'The text recognition models could not be downloaded (' + GetExceptionMessage + '). Install without them, or try again later.';
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    AddBinToPath();
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    RemoveBinFromPath();
end;
