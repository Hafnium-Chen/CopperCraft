Unicode True
SetCompressor /SOLID lzma
SetCompressorDictSize 64
!include "LogicLib.nsh"
!include "x64.nsh"

Name "CopperCraft Beta"
Icon "${ICON}"
UninstallIcon "${ICON}"
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\Programs\CopperCraft"
RequestExecutionLevel user

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_OK "CopperCraft requires 64-bit Windows."
    Abort
  ${EndIf}
  SetRegView 64
FunctionEnd

Page directory
Page instfiles
UninstPage uninstConfirm
UninstPage instfiles

Section "CopperCraft"
  SetOutPath "$INSTDIR"
  File "${BINARIES}/coppercraft.exe"
  ; The app is also the command line when started by this name: a second name for the same file, or a copy where the
  ; disk has no hard links.
  Delete "$INSTDIR\coppercraft-cli.exe"
  System::Call 'kernel32::CreateHardLinkW(w "$INSTDIR\coppercraft-cli.exe", w "$INSTDIR\coppercraft.exe", p 0) i .r0'
  ${If} $0 = 0
    CopyFiles /SILENT "$INSTDIR\coppercraft.exe" "$INSTDIR\coppercraft-cli.exe"
  ${EndIf}
  File /oname=CopperCraft.ico "${ICON}"
  CreateShortcut "$SMPROGRAMS\CopperCraft.lnk" "$INSTDIR\coppercraft.exe" "" "$INSTDIR\CopperCraft.ico"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\CopperCraft" "DisplayName" "CopperCraft Beta"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\CopperCraft" "DisplayIcon" "$INSTDIR\CopperCraft.ico"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\CopperCraft" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\CopperCraft" "UninstallString" '$\"$INSTDIR\Uninstall.exe$\"'
SectionEnd

Section "Uninstall"
  SetRegView 64
  Delete "$SMPROGRAMS\CopperCraft.lnk"
  Delete "$INSTDIR\coppercraft.exe"
  Delete "$INSTDIR\coppercraft-cli.exe"
  Delete "$INSTDIR\CopperCraft.ico"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\CopperCraft"
SectionEnd
