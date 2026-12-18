Unicode true
!include "MUI2.nsh"

!define APP_NAME "TaskMind"
!define APP_VERSION "0.2.0"
!define APP_PUBLISHER "TaskMind"
!define APP_EXE "TaskMind.exe"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\TaskMind"

Name "${APP_NAME} ${APP_VERSION}"
OutFile "..\release\TaskMind-0.2.0-x64.exe"
InstallDir "$LOCALAPPDATA\Programs\TaskMind"
InstallDirRegKey HKCU "Software\TaskMind" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma

!define MUI_ICON "..\resources\icon.ico"
!define MUI_UNICON "..\resources\icon.ico"
!define MUI_ABORTWARNING
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"

Section "TaskMind" SecMain
  SectionIn RO
  SetOutPath "$INSTDIR"
  File /oname=${APP_EXE} "..\target\release\taskmind-app.exe"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  WriteRegStr HKCU "Software\TaskMind" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "Software\TaskMind" "Version" "${APP_VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "${APP_PUBLISHER}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${APP_EXE}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" "$\"$INSTDIR\uninstall.exe$\""
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" "$\"$INSTDIR\uninstall.exe$\" /S"
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
  CreateDirectory "$SMPROGRAMS\TaskMind"
  CreateShortcut "$SMPROGRAMS\TaskMind\TaskMind.lnk" "$INSTDIR\${APP_EXE}"
  CreateShortcut "$SMPROGRAMS\TaskMind\卸载 TaskMind.lnk" "$INSTDIR\uninstall.exe"
  CreateShortcut "$DESKTOP\TaskMind.lnk" "$INSTDIR\${APP_EXE}"
SectionEnd

Section "Uninstall"
  Delete "$INSTDIR\${APP_EXE}"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\TaskMind\TaskMind.lnk"
  Delete "$SMPROGRAMS\TaskMind\卸载 TaskMind.lnk"
  RMDir "$SMPROGRAMS\TaskMind"
  Delete "$DESKTOP\TaskMind.lnk"
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "TaskMind"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "Software\TaskMind"
SectionEnd
