; Inno Setup script for the Windows installer.
; Built by .github/workflows/release.yml:
;   iscc /DAppVersion=0.1.0 /DBinDir=<folder with hutaca.exe> /DOutDir=<folder> packaging\windows\hutaca.iss

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef BinDir
  #define BinDir "..\..\target\release"
#endif
#ifndef OutDir
  #define OutDir "..\..\dist"
#endif

[Setup]
AppId={{6D0F5C1A-4B7E-4E8A-9C3B-2F1D8A7E5B40}
AppName=Hutaca IDE
AppVersion={#AppVersion}
AppVerName=Hutaca IDE {#AppVersion}
AppPublisher=Hutaca
AppPublisherURL=https://github.com/thanghuy/hutaca.ide.code
AppSupportURL=https://github.com/thanghuy/hutaca.ide.code/issues
AppCopyright=Copyright (c) 2026 Hutaca. MIT License.
; Version information of the setup .exe itself (antivirus heuristics and IT
; departments look at it).
VersionInfoCompany=Hutaca
VersionInfoCopyright=Copyright (c) 2026 Hutaca. MIT License.
VersionInfoDescription=Hutaca IDE Setup
VersionInfoProductName=Hutaca IDE
VersionInfoProductVersion={#AppVersion}
VersionInfoVersion={#AppVersion}
DefaultDirName={autopf}\Hutaca IDE
DefaultGroupName=Hutaca IDE
DisableProgramGroupPage=yes
; Install for everyone (admin) or just this user, the user's choice.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
ChangesEnvironment=yes
OutputDir={#OutDir}
OutputBaseFilename=Hutaca-{#AppVersion}-windows-x64-setup
SetupIconFile=..\icon.ico
UninstallDisplayIcon={app}\hutaca.exe
UninstallDisplayName=Hutaca IDE
LicenseFile=..\..\LICENSE
; No compression, on purpose: a small setup program followed by megabytes of
; LZMA data (entropy 8.0) is what packed malware looks like, and web gateways
; (Skyhigh/Trellix "BehavesLike.Win32.ObfuscatedPoly") block it. Stored files
; make the installer about twice as big but look like what they are.
Compression=none
WizardStyle=modern

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"
Name: "addtopath"; Description: "Add hutaca to PATH (open a folder with: hutaca <folder>)"; GroupDescription: "Other:"
Name: "contextmenu"; Description: "Add ""Open with Hutaca"" to folders in Explorer"; GroupDescription: "Other:"

[Files]
Source: "{#BinDir}\hutaca.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\scripts\install-debuggers.ps1"; DestDir: "{app}\scripts"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Hutaca IDE"; Filename: "{app}\hutaca.exe"
Name: "{autodesktop}\Hutaca IDE"; Filename: "{app}\hutaca.exe"; Tasks: desktopicon

[Registry]
; "Open with Hutaca" on a folder and on a folder's background.
Root: HKA; Subkey: "Software\Classes\Directory\shell\Hutaca"; ValueType: string; ValueName: ""; ValueData: "Open with Hutaca"; Flags: uninsdeletekey; Tasks: contextmenu
Root: HKA; Subkey: "Software\Classes\Directory\shell\Hutaca"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\hutaca.exe"""; Tasks: contextmenu
Root: HKA; Subkey: "Software\Classes\Directory\shell\Hutaca\command"; ValueType: string; ValueName: ""; ValueData: """{app}\hutaca.exe"" ""%1"""; Tasks: contextmenu
Root: HKA; Subkey: "Software\Classes\Directory\Background\shell\Hutaca"; ValueType: string; ValueName: ""; ValueData: "Open with Hutaca"; Flags: uninsdeletekey; Tasks: contextmenu
Root: HKA; Subkey: "Software\Classes\Directory\Background\shell\Hutaca"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\hutaca.exe"""; Tasks: contextmenu
Root: HKA; Subkey: "Software\Classes\Directory\Background\shell\Hutaca\command"; ValueType: string; ValueName: ""; ValueData: """{app}\hutaca.exe"" ""%V"""; Tasks: contextmenu

[Run]
Filename: "{app}\hutaca.exe"; Description: "{cm:LaunchProgram,Hutaca IDE}"; Flags: nowait postinstall skipifsilent

[Code]
{ PATH: the machine's for an install for everyone, the user's otherwise. }
function EnvRoot: Integer;
begin
  if IsAdminInstallMode then Result := HKEY_LOCAL_MACHINE else Result := HKEY_CURRENT_USER;
end;

function EnvKey: String;
begin
  if IsAdminInstallMode then
    Result := 'SYSTEM\CurrentControlSet\Control\Session Manager\Environment'
  else
    Result := 'Environment';
end;

procedure AddToPath(Dir: String);
var
  Path: String;
begin
  if not RegQueryStringValue(EnvRoot, EnvKey, 'Path', Path) then Path := '';
  if Pos(';' + Uppercase(Dir) + ';', ';' + Uppercase(Path) + ';') > 0 then exit;
  if (Path <> '') and (Copy(Path, Length(Path), 1) <> ';') then Path := Path + ';';
  RegWriteExpandStringValue(EnvRoot, EnvKey, 'Path', Path + Dir);
end;

procedure RemoveFromPath(Dir: String);
var
  Path: String;
  P: Integer;
begin
  if not RegQueryStringValue(EnvRoot, EnvKey, 'Path', Path) then exit;
  Path := ';' + Path + ';';
  P := Pos(';' + Uppercase(Dir) + ';', Uppercase(Path));
  if P = 0 then exit;
  Delete(Path, P, Length(Dir) + 1);
  Path := Copy(Path, 2, Length(Path) - 2);
  RegWriteExpandStringValue(EnvRoot, EnvKey, 'Path', Path);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and WizardIsTaskSelected('addtopath') then
    AddToPath(ExpandConstant('{app}'));
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    RemoveFromPath(ExpandConstant('{app}'));
end;
