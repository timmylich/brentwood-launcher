Unicode true
!include "MUI2.nsh"
!include "x64.nsh"
!include "WinVer.nsh"
Function .onInit
 ${IfNot} ${RunningX64}
 ${OrIfNot} ${AtLeastWin7}
   Goto unsupported
 ${EndIf}
 ${If} ${IsWin7}
 ${AndIfNot} ${AtLeastServicePack} 1
   unsupported:
   MessageBox MB_ICONSTOP "Требуется Windows 7 SP1 x64 или новее." /SD IDOK
   SetErrorLevel 3
   Abort
 ${EndIf}
 ; Setup and both Windows game helpers are 32-bit. Check their system DLL view.
 IfFileExists "$SYSDIR\ucrtbase.dll" +3
   MessageBox MB_ICONEXCLAMATION "Для запуска игры требуется Universal CRT (x86). Установите обновление Universal C Runtime для вашей версии Windows. Сам лаунчер можно установить сейчас." /SD IDOK
   Return
 IfFileExists "$SYSDIR\vcruntime140.dll" +2
   MessageBox MB_ICONEXCLAMATION "Для игры с точкой в нике требуется Visual C++ Redistributable (x86) с VCRUNTIME140.dll. Установите версию для вашей Windows. Установка лаунчера продолжится." /SD IDOK
FunctionEnd
!include "Win\COM.nsh"
!include "Win\Propkey.nsh"
Name "Brentwood Project"
OutFile "dist\BWP-Setup.exe"
InstallDir "$LOCALAPPDATA\SFRP"
RequestExecutionLevel user
AllowSkipFiles off
VIProductVersion "1.1.3.0"
VIAddVersionKey "ProductName" "Brentwood Project"
VIAddVersionKey "FileVersion" "1.1.3"
VIAddVersionKey "FileDescription" "Установка Brentwood Project"
VIAddVersionKey "LegalCopyright" "Brentwood Project"
!define MUI_ICON "assets\sfrp.ico"
!define MUI_UNICON "assets\sfrp.ico"
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\sfrp.exe"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Russian"
!ifndef ICON_HASH
!define ICON_HASH "brand"
!endif
!define UNKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\SFRP"
!macro LauncherShortcut path
 CreateShortcut "${path}" "$INSTDIR\sfrp.exe" "" "$INSTDIR\sfrp-${ICON_HASH}.ico" 0
 ; Match window::set_app_id, including when Explorer pins a copy of the link.
 System::Call 'shell32::SHGetPropertyStoreFromParsingName(w "${path}", p 0, i 2, g "${IID_IPropertyStore}", *p .r0) i.r1'
 ${If} $1 = 0
   System::Call '*${SYSSTRUCT_PROPERTYKEY}(${PKEY_AppUserModel_ID})p.r2'
   System::Call '*(&w32 "SFRP.Launcher")p.r3'
   System::Call '*${SYSSTRUCT_PROPVARIANT}(${VT_LPWSTR},,p r3)p.r4'
   ${IPropertyStore::SetValue} $0 '($2,$4)'
   ${IPropertyStore::Commit} $0 ""
   ${IUnknown::Release} $0 ""
   System::Free $4
   System::Free $3
   System::Free $2
 ${EndIf}
!macroend
!macro LauncherLock
 lock:
 System::Call 'kernel32::CreateFileW(w "$INSTDIR\launcher.lock", i 0x40000000, i 0, p 0, i 4, i 128, p 0) p.r8'
 ${If} $8 = -1
   MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Закройте лаунчер Brentwood Project и повторите попытку. Проверьте права записи в папку установки." /SD IDCANCEL IDRETRY lock
   SetErrorLevel 2
   Abort
 ${EndIf}
!macroend
Section
 SetShellVarContext current
 SetOutPath "$INSTDIR"
 !insertmacro LauncherLock
 StrCpy $9 0
 IfFileExists "$INSTDIR\sfrp.exe" 0 +2
   StrCpy $9 1
 File /oname=sfrp.setup.exe "target\release\sfrp.exe"
 replace:
 ; Older launchers do not hold launcher.lock. Never overwrite a running image in place.
 System::Call 'kernel32::MoveFileExW(w "$INSTDIR\sfrp.setup.exe", w "$INSTDIR\sfrp.exe", i 9) i.r7'
 ${If} $7 = 0
   MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Не удалось обновить sfrp.exe. Закройте лаунчер Brentwood Project и повторите попытку." /SD IDCANCEL IDRETRY replace
   Delete "$INSTDIR\sfrp.setup.exe"
   SetErrorLevel 2
   Abort
 ${EndIf}
 ; Hash-named so Explorer's icon cache cannot reuse a stale image for the same path.
 Delete "$INSTDIR\sfrp-*.ico"
 File /oname=sfrp-${ICON_HASH}.ico "assets\sfrp.ico"
 File /oname=OFL.txt "assets\Manrope-OFL.txt"
 WriteUninstaller "$INSTDIR\Uninstall.exe"
 ${If} $9 = 0
 ${OrIf} ${FileExists} "$DESKTOP\SFRP.lnk"
 ${OrIf} ${FileExists} "$DESKTOP\Brentwood Project.lnk"
   !insertmacro LauncherShortcut "$DESKTOP\Brentwood Project.lnk"
   IfFileExists "$DESKTOP\Brentwood Project.lnk" 0 +2
     Delete "$DESKTOP\SFRP.lnk"
 ${EndIf}
 ${If} $9 = 0
 ${OrIf} ${FileExists} "$SMPROGRAMS\SFRP.lnk"
 ${OrIf} ${FileExists} "$SMPROGRAMS\Brentwood Project.lnk"
   !insertmacro LauncherShortcut "$SMPROGRAMS\Brentwood Project.lnk"
   IfFileExists "$SMPROGRAMS\Brentwood Project.lnk" 0 +2
     Delete "$SMPROGRAMS\SFRP.lnk"
 ${EndIf}
 WriteRegStr HKCU "${UNKEY}" "DisplayName" "Brentwood Project"
 WriteRegStr HKCU "${UNKEY}" "DisplayVersion" "1.1.3"
 WriteRegStr HKCU "${UNKEY}" "DisplayIcon" "$INSTDIR\sfrp.exe"
 WriteRegStr HKCU "${UNKEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
 System::Call 'kernel32::CloseHandle(p r8)'
SectionEnd
Section "Uninstall"
 SetShellVarContext current
 !insertmacro LauncherLock
 remove_launcher:
 System::Call 'kernel32::DeleteFileW(w "$INSTDIR\sfrp.exe") i.r7 ?e'
 Pop $6
 ${If} $7 = 0
 ${AndIf} $6 != 2 ; ERROR_FILE_NOT_FOUND
   MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Не удалось удалить sfrp.exe. Закройте лаунчер Brentwood Project и повторите попытку." /SD IDCANCEL IDRETRY remove_launcher
   System::Call 'kernel32::CloseHandle(p r8)'
   SetErrorLevel 2
   Abort
 ${EndIf}
 Delete "$DESKTOP\SFRP.lnk"
 Delete "$DESKTOP\Brentwood Project.lnk"
 Delete "$SMPROGRAMS\SFRP.lnk"
 Delete "$SMPROGRAMS\Brentwood Project.lnk"
 Delete "$INSTDIR\sfrp-tile.ico"
 Delete "$INSTDIR\sfrp-mono.ico"
 Delete "$INSTDIR\sfrp-*.ico"
 Delete "$INSTDIR\omp-launcher.exe"
 Delete "$INSTDIR\samp_launcher.exe"
 Delete "$INSTDIR\update.exe"
 Delete "$INSTDIR\sfrp.update.exe"
 Delete "$INSTDIR\sfrp.update.part"
 Delete "$INSTDIR\launcher-shell.txt"
 Delete "$INSTDIR\OFL.txt"
 Delete "$INSTDIR\Uninstall.exe"
 DeleteRegKey HKCU "${UNKEY}"
 System::Call 'kernel32::CloseHandle(p r8)'
 Delete "$INSTDIR\launcher.lock"
 RMDir "$INSTDIR"
SectionEnd
