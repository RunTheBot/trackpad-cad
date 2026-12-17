Unicode true
!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "Sections.nsh"
!include "FileFunc.nsh"
!include "x64.nsh"

!ifndef APP_VERSION
  !error "APP_VERSION, VERSION_NUM, PAYLOAD_DIR, OUTPUT_FILE and UNINSTALL_INCLUDE are required."
!endif
!ifdef TEST_INSTALLER
  !define APP_NAME "TrackPad CAD Installer Test"
  !define APP_KEY "Software\TrackPad CAD\InstallerTest"
  !define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\TrackPad CAD Installer Test"
!else
  !define APP_NAME "TrackPad CAD"
  !define APP_KEY "Software\TrackPad CAD\Installer"
  !define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\TrackPad CAD"
!endif

Name "${APP_NAME} ${APP_VERSION}"
OutFile "${OUTPUT_FILE}"
InstallDir "$LOCALAPPDATA\Programs\${APP_NAME}"
InstallDirRegKey HKCU "${APP_KEY}" "InstallLocation"
RequestExecutionLevel user
SetCompressor /SOLID lzma
SetOverwrite on
ShowInstDetails show
ShowUninstDetails show
VIProductVersion "${VERSION_NUM}"
VIAddVersionKey /LANG=1033 "ProductName" "${APP_NAME}"
VIAddVersionKey /LANG=1033 "FileDescription" "${APP_NAME} per-user installer"
VIAddVersionKey /LANG=1033 "FileVersion" "${APP_VERSION}"
VIAddVersionKey /LANG=1033 "ProductVersion" "${APP_VERSION}"
VIAddVersionKey /LANG=1033 "LegalCopyright" "TrackPad CAD contributors"

!define MUI_ICON "${__FILEDIR__}\..\assets\icon.ico"
!define MUI_UNICON "${__FILEDIR__}\..\assets\icon.ico"
!define MUI_ABORTWARNING
!define MUI_WELCOMEPAGE_TEXT "Install ${APP_NAME} for your Windows account. Administrator rights are not needed.$\r$\n$\r$\nQuit TrackPad CAD from its tray menu before upgrading.$\r$\n$\r$\nAfter setup, load the included extension folder as an unpacked extension in your Chromium browser, then reload Onshape. Saved preferences are kept during upgrades and uninstall."
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\trackpad-cad.exe"
!define MUI_FINISHPAGE_RUN_PARAMETERS "--background"
!define MUI_FINISHPAGE_RUN_TEXT "Start TrackPad CAD in the system tray"
!define MUI_FINISHPAGE_SHOWREADME "$INSTDIR\extension"
!define MUI_FINISHPAGE_SHOWREADME_TEXT "Open browser helper folder"
!define MUI_FINISHPAGE_SHOWREADME_NOTCHECKED
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_UNPAGE_FINISH
!insertmacro MUI_LANGUAGE "English"

Section "TrackPad CAD and browser helper (required)" SEC_APP
  SectionIn RO
  SetShellVarContext current
  SetOutPath "$INSTDIR"
  File /r "${PAYLOAD_DIR}\*"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  WriteRegStr HKCU "${APP_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "TrackPad CAD"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\trackpad-cad.exe,0"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '$\"$INSTDIR\uninstall.exe$\"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '$\"$INSTDIR\uninstall.exe$\" /S'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "URLInfoAbout" "https://github.com/RunTheBot/trackpad-cad"
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "EstimatedSize" $0
  CreateDirectory "$SMPROGRAMS\${APP_NAME}"
  CreateShortcut "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk" "$INSTDIR\trackpad-cad.exe"
  CreateShortcut "$SMPROGRAMS\${APP_NAME}\Browser helper.lnk" "$WINDIR\explorer.exe" '$\"$INSTDIR\extension$\"'
  CreateShortcut "$SMPROGRAMS\${APP_NAME}\Uninstall.lnk" "$INSTDIR\uninstall.exe"
SectionEnd

Section /o "Desktop shortcut" SEC_DESKTOP
SectionEnd
Section /o "Start TrackPad CAD when I sign in" SEC_STARTUP
SectionEnd

Section "-Configure optional shortcuts"
  ${If} ${SectionIsSelected} ${SEC_DESKTOP}
    CreateShortcut "$DESKTOP\${APP_NAME}.lnk" "$INSTDIR\trackpad-cad.exe"
    WriteRegDWORD HKCU "${APP_KEY}" "DesktopShortcut" 1
  ${Else}
    Delete "$DESKTOP\${APP_NAME}.lnk"
    WriteRegDWORD HKCU "${APP_KEY}" "DesktopShortcut" 0
  ${EndIf}
  ${If} ${SectionIsSelected} ${SEC_STARTUP}
    CreateShortcut "$SMSTARTUP\${APP_NAME}.lnk" "$INSTDIR\trackpad-cad.exe" "--background"
    WriteRegDWORD HKCU "${APP_KEY}" "Startup" 1
  ${Else}
    Delete "$SMSTARTUP\${APP_NAME}.lnk"
    WriteRegDWORD HKCU "${APP_KEY}" "Startup" 0
  ${EndIf}
SectionEnd

Function .onInit
  SetShellVarContext current
  SetRegView 64
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "This package requires 64-bit Windows." /SD IDOK
    SetErrorLevel 2
    Abort
  ${EndIf}
  StrCpy $0 0
  ReadRegDWORD $0 HKCU "${APP_KEY}" "DesktopShortcut"
  ${If} $0 == 1
    !insertmacro SelectSection ${SEC_DESKTOP}
  ${EndIf}
  StrCpy $0 0
  ReadRegDWORD $0 HKCU "${APP_KEY}" "Startup"
  ${If} $0 == 1
    !insertmacro SelectSection ${SEC_STARTUP}
  ${EndIf}
FunctionEnd

Function un.onInit
  SetShellVarContext current
  SetRegView 64
FunctionEnd

!include "${UNINSTALL_INCLUDE}"
Section "Uninstall"
  SetShellVarContext current
  ; Remove the Fusion, Inventor and SolidWorks add-ins first, while the executable still exists. Best effort.
  ${If} ${FileExists} "$INSTDIR\trackpad-cad.exe"
    nsExec::Exec '"$INSTDIR\trackpad-cad.exe" uninstall-addins'
    Pop $0
  ${EndIf}
  ClearErrors
  Delete "$INSTDIR\trackpad-cad.exe"
  ${If} ${Errors}
    MessageBox MB_ICONSTOP "Quit TrackPad CAD from its tray menu, then run uninstall again." /SD IDOK
    SetErrorLevel 2
    Abort
  ${EndIf}
  !insertmacro RemoveInstalledFiles
  Delete "$INSTDIR\uninstall.exe"
  Delete "$DESKTOP\${APP_NAME}.lnk"
  Delete "$SMSTARTUP\${APP_NAME}.lnk"
  Delete "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk"
  Delete "$SMPROGRAMS\${APP_NAME}\Browser helper.lnk"
  Delete "$SMPROGRAMS\${APP_NAME}\Uninstall.lnk"
  RMDir "$SMPROGRAMS\${APP_NAME}"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "${APP_KEY}"
SectionEnd
