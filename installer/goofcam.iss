; Built by installer/build.sh. Needs Inno Setup 6.
#define Version "0.6.2"

[Setup]
AppId={{B40D65C6-CC5A-4A0B-875C-521265C6788F}
AppName=Goofcam
AppVersion={#Version}
AppPublisher=Goofcam
DefaultDirName={autopf}\Goofcam
DisableDirPage=yes
DisableProgramGroupPage=yes
PrivilegesRequired=admin
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; The virtual camera interface first appeared in Windows 11.
MinVersion=10.0.22000
AppMutex=GoofcamRunning
OutputDir=..\dist
OutputBaseFilename=GoofcamSetup-{#Version}
SetupIconFile=..\dist\stage\goofcam.ico
UninstallDisplayIcon={app}\goofcam.exe
Compression=lzma2/max
SolidCompression=yes
; Large enough to see that the program and the editor share most of their contents.
LZMADictionarySize=131072
; The compiler itself is a 32 bit program and has too little memory for that.
LZMAUseSeparateProcess=yes
WizardStyle=modern

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "tr"; MessagesFile: "compiler:Languages\Turkish.isl"

[CustomMessages]
en.Autostart=Start with Windows (stays next to the clock, camera off until needed)
en.Editor=Goofcam Effect Editor
tr.Editor=Goofcam Efekt Editörü
tr.Autostart=Windows ile başlat (saatin yanında bekler, gerekmedikçe kamera kapalı)
en.CameraFailed=The virtual camera could not be installed. Open Goofcam and press "Install the camera" to try again.
tr.CameraFailed=Sanal kamera kurulamadı. Yeniden denemek için Goofcam'i açıp "Kamerayı kur" düğmesine bas.

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"
Name: "autostart"; Description: "{cm:Autostart}"; Flags: unchecked

[Files]
Source: "..\dist\stage\*"; DestDir: "{app}"; Flags: recursesubdirs ignoreversion

[InstallDelete]
; Effects that a newer version no longer ships.
Type: filesandordirs; Name: "{app}\effects"

[Icons]
Name: "{autoprograms}\Goofcam"; Filename: "{app}\goofcam.exe"
Name: "{autoprograms}\{cm:Editor}"; Filename: "{app}\goofcam-editor.exe"
Name: "{autodesktop}\Goofcam"; Filename: "{app}\goofcam.exe"; Tasks: desktopicon

[Registry]
Root: HKLM; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Goofcam"; ValueData: """{app}\goofcam.exe"" --hidden"; Flags: uninsdeletevalue; Tasks: autostart

[Run]
Filename: "{app}\goofcam.exe"; Description: "{cm:LaunchProgram,Goofcam}"; Flags: nowait postinstall skipifsilent runasoriginaluser

[UninstallRun]
Filename: "{app}\goofcam.exe"; Parameters: "--uninstall-camera --quiet"; Flags: runhidden; RunOnceId: "camera"

[UninstallDelete]
Type: files; Name: "{app}\virtualcam_mf.dll"
Type: files; Name: "{app}\virtualcam_mf.old"

[Code]
procedure CurStepChanged(Step: TSetupStep);
var
  Code: Integer;
begin
  if Step = ssPostInstall then
    if (not Exec(ExpandConstant('{app}\goofcam.exe'), '--install-camera --quiet', '', SW_HIDE, ewWaitUntilTerminated, Code)) or (Code <> 0) then
      SuppressibleMsgBox(CustomMessage('CameraFailed'), mbError, MB_OK, IDOK);
end;
