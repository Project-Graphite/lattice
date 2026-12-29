[Setup]
AppId={{7C2B1B0E-5B0C-4C38-9C0B-2F1D7B9E6A41}
AppName=Lattice
AppVersion={#Version}
AppVerName=Lattice {#Version}
AppPublisher=Project Graphite
AppPublisherURL=https://github.com/Project-Graphite/lattice
AppSupportURL=https://github.com/Project-Graphite/lattice/issues
AppUpdatesURL=https://github.com/Project-Graphite/lattice/releases
AppCopyright=Copyright (c) 2026 Project Graphite contributors
VersionInfoVersion={#Version}
DefaultDirName={localappdata}\Programs\Lattice
DisableDirPage=yes
DisableProgramGroupPage=yes
LicenseFile={#Ready}\LICENSE
PrivilegesRequired=lowest
MinVersion=10.0.22000
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputBaseFilename=Lattice-Setup-{#Version}
SetupIconFile=..\assets\lattice.ico
UninstallDisplayIcon={app}\lattice.exe
UninstallDisplayName=Lattice
WizardStyle=modern dynamic
Compression=lzma2
SolidCompression=yes
CloseApplications=no

[Files]
Source: "{#Ready}\*"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Lattice"; Filename: "{app}\lattice.exe"; WorkingDir: "{%USERPROFILE}"; Comment: "Agents, terminals, folders, Git and the web in one window"

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "Lattice"; Flags: dontcreatekey uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\*\shell\Lattice"; Flags: dontcreatekey uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Directory\shell\Lattice"; Flags: dontcreatekey uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Directory\Background\shell\Lattice"; Flags: dontcreatekey uninsdeletekey

[Run]
Filename: "{app}\lattice.exe"; WorkingDir: "{%USERPROFILE}"; Description: "Open Lattice"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
Type: files; Name: "{app}\lattice.*"
Type: files; Name: "{app}\beacon-hook.*"
Type: dirifempty; Name: "{app}"

[Code]
var
  Marks: array of String;

function ProgramFile(Index: Integer; Ending: String): String;
begin
  if Index = 0 then Result := 'lattice' else Result := 'beacon-hook';
  Result := ExpandConstant('{app}\') + Result + Ending + '.exe';
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Index: Integer;
  Mark: String;
begin
  Result := '';
  SetArrayLength(Marks, 2);
  DelTree(ProgramFile(1, '.previous-*'), False, True, False);
  Mark := '.previous-' + GetDateTimeString('yyyymmddhhnnss', #0, #0);
  for Index := 0 to 1 do
    if FileExists(ProgramFile(Index, '')) then
    begin
      if not RenameFile(ProgramFile(Index, ''), ProgramFile(Index, Mark)) then
      begin
        Result := 'Lattice could not be replaced. Close it, then try again.';
        Exit;
      end;
      Marks[Index] := Mark;
      FileCopy(ProgramFile(Index, Mark), ProgramFile(Index, ''), True);
    end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Index: Integer;
begin
  if CurStep = ssPostInstall then
    for Index := 0 to 1 do
      if Marks[Index] <> '' then
      begin
        DeleteFile(ProgramFile(Index, Marks[Index]));
        Marks[Index] := '';
      end;
end;

procedure DeinitializeSetup();
var
  Index: Integer;
begin
  for Index := 0 to GetArrayLength(Marks) - 1 do
    if Marks[Index] <> '' then
    begin
      DeleteFile(ProgramFile(Index, ''));
      RenameFile(ProgramFile(Index, Marks[Index]), ProgramFile(Index, ''));
    end;
end;

function Answer(Asked: String): Integer;
begin
  if not Exec(ExpandConstant('{app}\lattice.exe'), Asked, '', SW_HIDE, ewWaitUntilTerminated, Result) then
    Result := -1;
end;

function IsClosed(): Boolean;
begin
  Result := True;
  while Result and CheckForMutexes('Local\Project-Graphite.Lattice') do
    Result := SuppressibleMsgBox('Close Lattice first, then try again.', mbError, MB_RETRYCANCEL, IDCANCEL) = IDRETRY;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
  begin
    if not IsClosed() then
      Abort;
    if Answer('--stop-keepers') <> 0 then
      SuppressibleMsgBox('Some sessions could not be stopped. They end when you sign out of Windows.', mbError, MB_OK, IDOK);
    if Answer('--disconnect-agents') <> 0 then
      SuppressibleMsgBox('Some agents could not be disconnected, so their settings still name the helper in ' + ExpandConstant('{localappdata}\Beacon') + '. Leave that folder in place. To finish, install Lattice again and choose Disconnect for each agent in Settings.', mbError, MB_OK, IDOK);
  end;
end;

function InitializeUninstall(): Boolean;
var
  Running: Integer;
  Asked: String;
begin
  Result := IsClosed();
  if not Result then
    Exit;
  Running := Answer('--keepers');
  if Running = 1 then
    Asked := '1 session is still running. Uninstalling stops it.'
  else
    Asked := IntToStr(Running) + ' sessions are still running. Uninstalling stops them.';
  if Running > 0 then
    Result := SuppressibleMsgBox(Asked, mbConfirmation, MB_OKCANCEL, IDOK) = IDOK;
end;
