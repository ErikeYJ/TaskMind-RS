Unicode true
!include "MUI2.nsh"

!define APP_NAME "TaskMind"
!define INSTALL_NAME "TaskMind-RS"
!define APP_VERSION "0.3.2"
!define APP_PUBLISHER "TaskMind"
!define APP_EXE "TaskMind.exe"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\TaskMind-RS"

Name "${INSTALL_NAME} ${APP_VERSION}"
OutFile "..\release\TaskMind-0.3.2-x64.exe"
InstallDir "$LOCALAPPDATA\Programs\${INSTALL_NAME}"
InstallDirRegKey HKCU "Software\${INSTALL_NAME}" "InstallDir"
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

Section "TaskMind-RS" SecMain
  SectionIn RO
  SetOutPath "$INSTDIR"
  File /oname=${APP_EXE} "..\target\release\taskmind-app.exe"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  WriteRegStr HKCU "Software\${INSTALL_NAME}" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "Software\${INSTALL_NAME}" "Version" "${APP_VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${INSTALL_NAME}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "${APP_PUBLISHER}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${APP_EXE}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" "$\"$INSTDIR\uninstall.exe$\""
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" "$\"$INSTDIR\uninstall.exe$\" /S"
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
  ; 覆盖安装时先删除旧快捷方式，再以新版 exe 的图标重建
  Delete "$DESKTOP\${INSTALL_NAME}.lnk"
  Delete "$SMPROGRAMS\${INSTALL_NAME}\${INSTALL_NAME}.lnk"
  CreateDirectory "$SMPROGRAMS\${INSTALL_NAME}"
  CreateShortcut "$SMPROGRAMS\${INSTALL_NAME}\${INSTALL_NAME}.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_EXE}" 0
  CreateShortcut "$SMPROGRAMS\${INSTALL_NAME}\卸载 ${INSTALL_NAME}.lnk" "$INSTDIR\uninstall.exe"
  CreateShortcut "$DESKTOP\${INSTALL_NAME}.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_EXE}" 0
  ; 刷新 Shell 图标缓存：先通知应用的 exe 与快捷方式更新，再广播关联变更
  System::Call 'shell32::SHChangeNotify(i 0x00002000, i 0x0005, w "$INSTDIR\${APP_EXE}", p 0)'
  System::Call 'shell32::SHChangeNotify(i 0x00002000, i 0x0005, w "$DESKTOP\${INSTALL_NAME}.lnk", p 0)'
  System::Call 'shell32::SHChangeNotify(i 0x00002000, i 0x0005, w "$SMPROGRAMS\${INSTALL_NAME}\${INSTALL_NAME}.lnk", p 0)'
  System::Call 'shell32::SHChangeNotify(i 0x00001000, i 0x0005, w "$DESKTOP", p 0)'
  System::Call 'shell32::SHChangeNotify(i 0x00001000, i 0x0005, w "$SMPROGRAMS", p 0)'
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0x00001000, p 0, p 0)'
SectionEnd

Section "Uninstall"
  Delete "$INSTDIR\${APP_EXE}"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${INSTALL_NAME}\${INSTALL_NAME}.lnk"
  Delete "$SMPROGRAMS\${INSTALL_NAME}\卸载 ${INSTALL_NAME}.lnk"
  RMDir "$SMPROGRAMS\${INSTALL_NAME}"
  Delete "$DESKTOP\${INSTALL_NAME}.lnk"
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${INSTALL_NAME}"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "Software\${INSTALL_NAME}"
SectionEnd
