Unicode True
!include "LogicLib.nsh"
!include "x64.nsh"

Name "CopperCraft"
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
  File "${BINARIES}/coppercraft-cli.exe"
  CreateShortcut "$SMPROGRAMS\CopperCraft.lnk" "$INSTDIR\coppercraft.exe"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\CopperCraft" "DisplayName" "CopperCraft"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\CopperCraft" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\CopperCraft" "UninstallString" '$\"$INSTDIR\Uninstall.exe$\"'
SectionEnd

Section "Uninstall"
  SetRegView 64
  Delete "$SMPROGRAMS\CopperCraft.lnk"
  Delete "$INSTDIR\coppercraft.exe"
  Delete "$INSTDIR\coppercraft-cli.exe"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\CopperCraft"
SectionEnd
