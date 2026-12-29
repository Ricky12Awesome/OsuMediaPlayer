Unicode True
!include "MUI2.nsh"
!include "x64.nsh"

Name "OsuMediaPlayer"
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\Programs\OsuMediaPlayer"
RequestExecutionLevel user

!define MUI_FINISHPAGE_SHOWREADME "$INSTDIR\Runtime requirements.txt"
!define MUI_FINISHPAGE_SHOWREADME_TEXT "Read the libmpv2 installation instructions"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "OsuMediaPlayer requires a 64-bit Windows system."
    Abort
  ${EndIf}
FunctionEnd

Section "Install"
  SetOutPath "$INSTDIR"
  File "${STAGE}\osu-media-player.exe"
  File "${STAGE}\Runtime requirements.txt"
  File /r "${STAGE}\licenses"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\OsuMediaPlayer.lnk" "$INSTDIR\osu-media-player.exe"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\OsuMediaPlayer" "DisplayName" "OsuMediaPlayer"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\OsuMediaPlayer" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\OsuMediaPlayer" "UninstallString" '"$INSTDIR\Uninstall.exe"'
SectionEnd

Section "Uninstall"
  Delete "$SMPROGRAMS\OsuMediaPlayer.lnk"
  Delete "$INSTDIR\osu-media-player.exe"
  Delete "$INSTDIR\Runtime requirements.txt"
  Delete "$INSTDIR\licenses\LICENSE"
  Delete "$INSTDIR\licenses\GPUI-LICENSE"
  Delete "$INSTDIR\licenses\Lucide-LICENSE"
  Delete "$INSTDIR\licenses\Nunito-LICENSE"
  Delete "$INSTDIR\licenses\Realm-Core-LICENSE"
  RMDir "$INSTDIR\licenses"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\OsuMediaPlayer"
SectionEnd
