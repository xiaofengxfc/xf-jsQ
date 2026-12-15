; XF Accelerator 安装包（NSIS）。
;
; 用 makensis 编译：
;   makensis /DVERSION=0.8.0 /DSRCDIR=target\release installer\xf-accelerator.nsi
;
; 几个刻意的选择：
; - 按用户安装到 %LOCALAPPDATA%\Programs，不要求管理员（旧版 NSIS 是 perMachine=false）。
;   需要 TUN 时由程序自己走「以管理员重启」，而不是让整个安装过程提权。
; - 卸载不删用户数据：%APPDATA%\xf-accelerator 里是订阅、设置和累计时长，
;   删了等于让用户重新导入订阅。只在用户明确勾选时才清。

Unicode true
!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "LogicLib.nsh"

!ifndef VERSION
  !define VERSION "0.0.0"
!endif
; 仓库根目录（绝对路径）。用 makensis /DROOT=... 传入；
; 各文件路径都从这里推导，避免"相对 installer/ 还是相对 target/release"的混乱。
!ifndef ROOT
  !define ROOT ".."
!endif
!define RELEASE "${ROOT}\target\release"

!define APP_NAME "XF Accelerator"
!define APP_EXE "xf-desktop.exe"
!define APP_ID "com.xiaofengxfc.xfaccelerator"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\XFAccelerator"
!define DATA_DIR "$APPDATA\xf-accelerator"

Name "${APP_NAME}"
OutFile "XF-Accelerator-Setup-${VERSION}.exe"
InstallDir "$LOCALAPPDATA\Programs\XF Accelerator"
InstallDirRegKey HKCU "Software\XFAccelerator" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma

!define MUI_ABORTWARNING
!define MUI_ICON "${ROOT}\build\icon.ico"
!define MUI_UNICON "${ROOT}\build\icon.ico"
; 安装完直接给一个「启动 XF Accelerator」的勾选项：以前装完什么提示都没有，
; 用户只能自己去桌面找快捷方式。
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_TEXT "启动 ${APP_NAME}"
!define MUI_FINISHPAGE_RUN_FUNCTION "LaunchApp"

!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"

Section "主程序" SecMain
  SetOutPath "$INSTDIR"

  ; 旧版（Electron）装在旁边的 xf-accelerator 目录，包名不同但功能相同。
  ; 升级时必须把它静默卸掉，否则用户桌面上会并排出现两个「XF Accelerator」。
  ; 它的卸载器默认保留 %APPDATA%\xf-accelerator\data，订阅和累计时长不会丢。
  ${If} ${FileExists} "$LOCALAPPDATA\Programs\xf-accelerator\Uninstall XF Accelerator.exe"
    DetailPrint "正在卸载旧版客户端..."
    ExecWait '"$LOCALAPPDATA\Programs\xf-accelerator\Uninstall XF Accelerator.exe" /S' $0
    ; electron-builder 的卸载器是异步收尾的，等它把目录清完再继续。
    Sleep 2000
  ${EndIf}

  ; 旧版本如果还在跑，先让它退出：否则文件被占用，安装会失败。
  nsExec::Exec 'taskkill /IM "${APP_EXE}" /F'

  File "${RELEASE}\xf-desktop.exe"

  ; 内核跟着可执行文件走（程序会找 <exe目录>\core）。
  SetOutPath "$INSTDIR\core"
  File "${ROOT}\core\mihomo.exe"
  ; GeoIP 库随包内置：内核只从 `-d`（%APPDATA% 的数据目录）读 geoip.metadb，
  ; 所以程序启动时会把它复制过去。没有这一份，全新安装的机器上规则代理只剩域名
  ; 清单可分国内流量，IP 直连的目标全走境外节点。打包时缺文件就让 makensis 报错。
  File "${ROOT}\core\geoip.metadb"
  ; GeoSite 库同样随包内置：规则代理的 GEOSITE,cn 兜底与 DNS 分流策略都要它，
  ; 程序启动时复制进数据目录。缺文件就让 makensis 报错。
  File "${ROOT}\core\geosite.dat"
  ; TUN 模式必须有 wintun.dll，并且要和 mihomo.exe 放在同一目录。
  ; 这里不再用 /nonfatal：缺了这个 DLL 的安装包装完一开 TUN 就失败，
  ; 让打包当场报错，比把坏包发给用户强。
  File "${ROOT}\core\wintun.dll"

  ; 0.8.7 及更早版本还带游戏清单与封面，现在已经没有代码读它们：
  ; 升级时不删掉，这 6 MB 会一直留在安装目录里。
  RMDir /r "$INSTDIR\public"
  RMDir /r "$INSTDIR\shared"

  WriteRegStr HKCU "Software\XFAccelerator" "InstallDir" "$INSTDIR"
  ; 任务栏/通知归属要和程序里 SetCurrentProcessExplicitAppUserModelID 一致。
  WriteRegStr HKCU "Software\Classes\AppUserModelId\${APP_ID}" "DisplayName" "${APP_NAME}"

  ; 快捷方式显式指定 exe 里的第 0 号图标：exe 现在自带图标资源，
  ; 不写也能继承，但写明白就不会因为资源顺序变化而变成空白图标。
  CreateDirectory "$SMPROGRAMS\${APP_NAME}"
  CreateShortCut "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_EXE}" 0
  CreateShortCut "$DESKTOP\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_EXE}" 0

  WriteUninstaller "$INSTDIR\uninstall.exe"

  ; 让程序出现在「应用和功能」里。
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\${APP_EXE},0"
  WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  ; 静默卸载的写法，Windows 的「应用和功能」清理与第三方卸载工具会读它。
  WriteRegStr HKCU "${UNINST_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegStr HKCU "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "Publisher" "xiaofengxfc"
  ; 「应用和功能」里的体积（KB）：不写的话那一列是空的。
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${UNINST_KEY}" "EstimatedSize" "$0"
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  nsExec::Exec 'taskkill /IM "${APP_EXE}" /F'

  Delete "$INSTDIR\xf-desktop.exe"
  Delete "$INSTDIR\uninstall.exe"
  RMDir /r "$INSTDIR\core"
  RMDir /r "$INSTDIR\shared"
  RMDir /r "$INSTDIR\public"
  RMDir "$INSTDIR"

  Delete "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk"
  RMDir "$SMPROGRAMS\${APP_NAME}"
  Delete "$DESKTOP\${APP_NAME}.lnk"

  DeleteRegKey HKCU "${UNINST_KEY}"
  DeleteRegKey HKCU "Software\XFAccelerator"
  DeleteRegKey HKCU "Software\Classes\AppUserModelId\${APP_ID}"

  ; 用户数据（订阅、设置、累计时长）默认保留：删掉等于让用户重新导入订阅。
  ; 想清干净就用「静默卸载」加 /CLEANDATA：
  ;   uninstall.exe /S /CLEANDATA
SectionEnd

; 用 ShellExecute 而不是 Exec（CreateProcess）启动主程序：
; 用户给 exe 勾了「以管理员身份运行」兼容性标记、或程序清单要求提权时，
; CreateProcess 会直接失败（错误 740），安装完成点「启动」什么都不会打开；
; ShellExecute 会走系统的 UAC 提权流程。
Function LaunchApp
  ExecShell "open" "$INSTDIR\${APP_EXE}"
FunctionEnd

Function .onInit
  ${GetParameters} $R0
  ; electron-updater 拉起安装包时会带 --updated：也按静默处理，
  ; 否则从旧版升级时用户会看到安装向导，以为出错了。
  ${GetOptions} $R0 "--updated" $R2
  ${IfNot} ${Errors}
    SetSilent silent
  ${EndIf}
  ${GetOptions} $R0 "/CLEANDATA" $R1
  ${If} ${Errors}
  ${Else}
    RMDir /r "${DATA_DIR}"
  ${EndIf}
FunctionEnd
