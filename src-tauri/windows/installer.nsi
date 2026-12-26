; Pluckr 自己的安装模板（tauri.conf.json → bundle.windows.nsis.template）。
; 原文是 Tauri 打包器自带的模板：tauri-apps/tauri 仓库，标签 tauri-bundler-v2.10.4（@tauri-apps/cli 2.12.4 用的就是它），
; crates/tauri-bundler/src/bundle/windows/nsis/installer.nsi。改了七处，搜 [pluckr]：
; 1. 已经装过时不再显示「安装前卸载 / 不卸载」那一页，一律直接覆盖安装。
;    原因：旧升新时那一页默认选的是「安装前卸载」，会带界面运行旧的卸载程序（上面有「删除应用数据」的勾），还会把开机自启清掉。
; 2、3. 跳过只有一个「下一步」的欢迎页；装完自动跳到完成页，不停在进度页等点「下一步」。
; 4. 安装、卸载界面的语言按系统定：中文系统用中文，其它一律英文，见 PluckrPickLanguage。
; 5. 文件搜索（由 Everything 提供，默认勾上）是单独的一节，在安装选项页上勾选。WebView2 那一节改成隐藏的（名字前加 -），
;    主程序那一节有了名字、不能取消；文件搜索那一节、默认勾不勾（PluckrRestoreComponents）在主程序那一节后面。
; 6. 安装、卸载界面照 PowerToys 的安装程序：一个窗口三页「安装选项 → 正在安装 → 完成」，
;    白底，左上角软件图标、名称和版本，按钮都是 Windows 原生控件。选项页（安装位置、文件搜索）代替原来的选择组件页和目录页；
;    进度页还是 NSIS 的 MUI_PAGE_INSTFILES，只在显示时改样子；完成页自己画。页眉、「Nullsoft Install System」字样不显示。
;    代码在文件后面「[pluckr] 安装界面」一节。
; 7. 已经装着时，这次一律装到原来的位置，见 PluckrKeepLocation。
; 升级 Tauri 时：拿新版本的模板原文和这份对一遍，把这几处改动搬过去。

Unicode true
ManifestDPIAware true
; Add in `dpiAwareness` `PerMonitorV2` to manifest for Windows 10 1607+ (note this should not affect lower versions since they should be able to ignore this and pick up `dpiAware` `true` set by `ManifestDPIAware true`)
; Currently undocumented on NSIS's website but is in the Docs folder of source tree, see
; https://github.com/kichik/nsis/blob/5fc0b87b819a9eec006df4967d08e522ddd651c9/Docs/src/attributes.but#L286-L300
; https://github.com/tauri-apps/tauri/pull/10106
ManifestDPIAwareness PerMonitorV2

!if "{{compression}}" == "none"
  SetCompress off
!else
  ; Set the compression algorithm. We default to LZMA.
  SetCompressor /SOLID "{{compression}}"
!endif

; Keep above !include to stay ahead of any plugin command
; see https://github.com/tauri-apps/tauri/pull/15422#discussion_r3289239624
{{#if signed_plugins_path}}
!addplugindir "{{signed_plugins_path}}"
{{/if}}

!include MUI2.nsh
!include FileFunc.nsh
!include x64.nsh
!include WordFunc.nsh
!include "utils.nsh"
!include "FileAssociation.nsh"
!include "Win\COM.nsh"
!include "Win\Propkey.nsh"
!include "Win\RestartManager.nsh"
!include "StrFunc.nsh"
${StrCase}
${StrLoc}

{{#if installer_hooks}}
!include "{{installer_hooks}}"
{{/if}}

!define WEBVIEW2APPGUID "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"

!define MANUFACTURER "{{manufacturer}}"
!define PRODUCTNAME "{{product_name}}"
!define VERSION "{{version}}"
!define VERSIONWITHBUILD "{{version_with_build}}"
!define HOMEPAGE "{{homepage}}"
!define INSTALLMODE "{{install_mode}}"
!define LICENSE "{{license}}"
!define INSTALLERICON "{{installer_icon}}"
!define SIDEBARIMAGE "{{sidebar_image}}"
!define HEADERIMAGE "{{header_image}}"
!define UNINSTALLERICON "{{uninstaller_icon}}"
!define UNINSTALLERHEADERIMAGE "{{uninstaller_header_image}}"
!define MAINBINARYNAME "{{main_binary_name}}"
!define MAINBINARYSRCPATH "{{main_binary_path}}"
!define BUNDLEID "{{bundle_id}}"
!define COPYRIGHT "{{copyright}}"
!define OUTFILE "{{out_file}}"
!define ARCH "{{arch}}"
!define ADDITIONALPLUGINSPATH "{{additional_plugins_path}}"
!define ALLOWDOWNGRADES "{{allow_downgrades}}"
!define DISPLAYLANGUAGESELECTOR "{{display_language_selector}}"
!define INSTALLWEBVIEW2MODE "{{install_webview2_mode}}"
!define WEBVIEW2INSTALLERARGS "{{webview2_installer_args}}"
!define WEBVIEW2BOOTSTRAPPERPATH "{{webview2_bootstrapper_path}}"
!define WEBVIEW2INSTALLERPATH "{{webview2_installer_path}}"
!define MINIMUMWEBVIEW2VERSION "{{minimum_webview2_version}}"
!define UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCTNAME}"
!define MANUKEY "Software\${MANUFACTURER}"
!define MANUPRODUCTKEY "${MANUKEY}\${PRODUCTNAME}"
!define UNINSTALLERSIGNCOMMAND "{{uninstaller_sign_cmd}}"
!define ESTIMATEDSIZE "{{estimated_size}}"
!define STARTMENUFOLDER "{{start_menu_folder}}"

Var PassiveMode
Var UpdateMode
Var NoShortcutMode
Var WixMode
Var OldMainBinaryName
Var PluckrLocked   ; 1 = 已经装着，安装位置不能改（PluckrKeepLocation）

Name "${PRODUCTNAME}"
; [pluckr] 不显示「Nullsoft Install System」字样（原文是 BrandingText "${COPYRIGHT}"，没写版权时 NSIS 会填自己的名字）
BrandingText " "
OutFile "${OUTFILE}"

; We don't actually use this value as default install path,
; it's just for nsis to append the product name folder in the directory selector
; https://nsis.sourceforge.io/Reference/InstallDir
!define PLACEHOLDER_INSTALL_DIR "placeholder\${PRODUCTNAME}"
InstallDir "${PLACEHOLDER_INSTALL_DIR}"

VIProductVersion "${VERSIONWITHBUILD}"
VIAddVersionKey "ProductName" "${PRODUCTNAME}"
VIAddVersionKey "FileDescription" "${PRODUCTNAME}"
VIAddVersionKey "LegalCopyright" "${COPYRIGHT}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"

# additional plugins
!addplugindir "${ADDITIONALPLUGINSPATH}"

; Uninstaller signing command
!if "${UNINSTALLERSIGNCOMMAND}" != ""
  !uninstfinalize '${UNINSTALLERSIGNCOMMAND}'
!endif

; Handle install mode, `perUser`, `perMachine` or `both`
!if "${INSTALLMODE}" == "perMachine"
  RequestExecutionLevel admin
!endif

!if "${INSTALLMODE}" == "currentUser"
  RequestExecutionLevel user
!endif

!if "${INSTALLMODE}" == "both"
  !define MULTIUSER_MUI
  !define MULTIUSER_INSTALLMODE_INSTDIR "${PRODUCTNAME}"
  !define MULTIUSER_INSTALLMODE_COMMANDLINE
  !if "${ARCH}" == "x64"
    !define MULTIUSER_USE_PROGRAMFILES64
  !else if "${ARCH}" == "arm64"
    !define MULTIUSER_USE_PROGRAMFILES64
  !endif
  !define MULTIUSER_INSTALLMODE_DEFAULT_REGISTRY_KEY "${UNINSTKEY}"
  !define MULTIUSER_INSTALLMODE_DEFAULT_REGISTRY_VALUENAME "CurrentUser"
  !define MULTIUSER_INSTALLMODEPAGE_SHOWUSERNAME
  !define MULTIUSER_INSTALLMODE_FUNCTION RestorePreviousInstallLocation
  !define MULTIUSER_EXECUTIONLEVEL Highest
  !include MultiUser.nsh
!endif

; Installer icon
!if "${INSTALLERICON}" != ""
  !define MUI_ICON "${INSTALLERICON}"
!endif

; Installer sidebar image
!if "${SIDEBARIMAGE}" != ""
  !define MUI_WELCOMEFINISHPAGE_BITMAP "${SIDEBARIMAGE}"
!endif

; Enable header images for installer and uninstaller pages when either image is configured.
!if "${HEADERIMAGE}" != ""
  !define MUI_HEADERIMAGE
!else if "${UNINSTALLERHEADERIMAGE}" != ""
  !define MUI_HEADERIMAGE
!endif

; Installer header image
!if "${HEADERIMAGE}" != ""
  !define MUI_HEADERIMAGE_BITMAP "${HEADERIMAGE}"
!endif

; Uninstaller header image
!if "${UNINSTALLERHEADERIMAGE}" != ""
  !define MUI_HEADERIMAGE_UNBITMAP "${UNINSTALLERHEADERIMAGE}"
!endif

; Uninstaller icon
!if "${UNINSTALLERICON}" != ""
  !define MUI_UNICON "${UNINSTALLERICON}"
!endif

; Define registry key to store installer language
!define MUI_LANGDLL_REGISTRY_ROOT "HKCU"
!define MUI_LANGDLL_REGISTRY_KEY "${MANUPRODUCTKEY}"
!define MUI_LANGDLL_REGISTRY_VALUENAME "Installer Language"

; Installer pages, must be ordered as they appear
; 1. Welcome Page
; [pluckr] 不显示欢迎页（原文是 SkipIfPassive）
!define MUI_PAGE_CUSTOMFUNCTION_PRE Skip
!insertmacro MUI_PAGE_WELCOME

; 2. License Page (if defined)
!if "${LICENSE}" != ""
  !define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
  !insertmacro MUI_PAGE_LICENSE "${LICENSE}"
!endif

; 3. Install mode (if it is set to `both`)
!if "${INSTALLMODE}" == "both"
  !define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
  !insertmacro MULTIUSER_PAGE_INSTALLMODE
!endif

; 4. Custom page to ask user if he wants to reinstall/uninstall
;    only if a previous installation was detected
Var ReinstallPageCheck
Page custom PageReinstall PageLeaveReinstall

; Find a previous WiX installation and set $R6 to its uninstall registry key, or to "" if none.
;
; A WiX installer stores the installation info in registry
; using a UUID and so we have to loop through all keys under
; `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall`
; and check if `DisplayName` and `Publisher` keys match ${PRODUCTNAME} and ${MANUFACTURER}
;
; This has a potential issue that there maybe another installation that matches
; our ${PRODUCTNAME} and ${MANUFACTURER} but wasn't installed by our WiX installer,
; however, this should be fine since the user will have to confirm the uninstallation
; and they can chose to abort it if doesn't make sense.
Function FindWixInstall
  StrCpy $R6 ""
  StrCpy $0 0
  wix_loop:
    EnumRegKey $1 HKLM "SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall" $0
    StrCmp $1 "" wix_loop_done ; Exit loop if there is no more keys to loop on
    IntOp $0 $0 + 1
    ReadRegStr $R0 HKLM "SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\$1" "DisplayName"
    ReadRegStr $R1 HKLM "SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\$1" "Publisher"
    StrCmp "$R0$R1" "${PRODUCTNAME}${MANUFACTURER}" 0 wix_loop
    ReadRegStr $R0 HKLM "SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\$1" "UninstallString"
    ${StrCase} $R1 $R0 "L"
    ${StrLoc} $R0 $R1 "msiexec" ">"
    StrCmp $R0 0 0 wix_loop_done
    StrCpy $R6 "SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\$1"
  wix_loop_done:
FunctionEnd

Function PageReinstall
  ; Uninstall previous WiX installation if exists.
  Call FindWixInstall
  ${If} $R6 != ""
    StrCpy $WixMode 1
    Goto compare_version
  ${EndIf}

  ; Check if there is an existing installation, if not, abort the reinstall page
  ReadRegStr $R0 SHCTX "${UNINSTKEY}" ""
  ReadRegStr $R1 SHCTX "${UNINSTKEY}" "UninstallString"
  ${IfThen} "$R0$R1" == "" ${|} Abort ${|}

  ; [pluckr] 已经装过也不显示这一页，直接覆盖安装（说明见文件开头）。
  ; Abort 在页面的创建函数里 = 跳过这一页，下面的 PageLeaveReinstall 也不会被调用，所以不会去运行旧的卸载程序
  Abort

  ; Compare this installar version with the existing installation
  ; and modify the messages presented to the user accordingly
  compare_version:
  StrCpy $R4 "$(older)"
  ${If} $WixMode = 1
    ReadRegStr $R0 HKLM "$R6" "DisplayVersion"
  ${Else}
    ReadRegStr $R0 SHCTX "${UNINSTKEY}" "DisplayVersion"
  ${EndIf}
  ${IfThen} $R0 == "" ${|} StrCpy $R4 "$(unknown)" ${|}

  nsis_tauri_utils::SemverCompare "${VERSION}" $R0
  Pop $R0

  ; Read the install choice header through $R5 so a custom language file that only
  ; defines the misspelled `choowHowToInstall` still shows its own text
  ; TODO: remove the `choowHowToInstall` fallback in a future major version
  StrCpy $R5 "$(chooseHowToInstall)"
  ${IfThen} $R5 == "" ${|} StrCpy $R5 "$(choowHowToInstall)" ${|}

  ; Reinstalling the same version
  ${If} $R0 = 0
    StrCpy $R1 "$(alreadyInstalledLong)"
    StrCpy $R2 "$(addOrReinstall)"
    StrCpy $R3 "$(uninstallApp)"
    !insertmacro MUI_HEADER_TEXT "$(alreadyInstalled)" "$(chooseMaintenanceOption)"
  ; Upgrading
  ${ElseIf} $R0 = 1
    StrCpy $R1 "$(olderOrUnknownVersionInstalled)"
    StrCpy $R2 "$(uninstallBeforeInstalling)"
    StrCpy $R3 "$(dontUninstall)"
    !insertmacro MUI_HEADER_TEXT "$(alreadyInstalled)" "$R5"
  ; Downgrading
  ${ElseIf} $R0 = -1
    StrCpy $R1 "$(newerVersionInstalled)"
    StrCpy $R2 "$(uninstallBeforeInstalling)"
    !if "${ALLOWDOWNGRADES}" == "true"
      StrCpy $R3 "$(dontUninstall)"
    !else
      StrCpy $R3 "$(dontUninstallDowngrade)"
    !endif
    !insertmacro MUI_HEADER_TEXT "$(alreadyInstalled)" "$R5"
  ${Else}
    Abort
  ${EndIf}

  ; Skip showing the page if passive
  ;
  ; Note that we don't call this earlier at the beginning
  ; of this function because we need to populate some variables
  ; related to current installed version if detected and whether
  ; we are downgrading or not.
  ${If} $PassiveMode = 1
    Call PageLeaveReinstall
  ${Else}
    nsDialogs::Create 1018
    Pop $R4
    ${IfThen} $(^RTL) = 1 ${|} nsDialogs::SetRTL $(^RTL) ${|}

    ${NSD_CreateLabel} 0 0 100% 24u $R1
    Pop $R1

    ${NSD_CreateRadioButton} 30u 50u -30u 8u $R2
    Pop $R2
    ${NSD_OnClick} $R2 PageReinstallUpdateSelection

    ${NSD_CreateRadioButton} 30u 70u -30u 8u $R3
    Pop $R3
    ; Disable this radio button if downgrading and downgrades are disabled
    !if "${ALLOWDOWNGRADES}" == "false"
      ${IfThen} $R0 = -1 ${|} EnableWindow $R3 0 ${|}
    !endif
    ${NSD_OnClick} $R3 PageReinstallUpdateSelection

    ; Check the first radio button if this the first time
    ; we enter this page or if the second button wasn't
    ; selected the last time we were on this page
    ${If} $ReinstallPageCheck <> 2
      SendMessage $R2 ${BM_SETCHECK} ${BST_CHECKED} 0
    ${Else}
      SendMessage $R3 ${BM_SETCHECK} ${BST_CHECKED} 0
    ${EndIf}

    ${NSD_SetFocus} $R2
    nsDialogs::Show
  ${EndIf}
FunctionEnd
Function PageReinstallUpdateSelection
  ${NSD_GetState} $R2 $R1
  ${If} $R1 == ${BST_CHECKED}
    StrCpy $ReinstallPageCheck 1
  ${Else}
    StrCpy $ReinstallPageCheck 2
  ${EndIf}
FunctionEnd
Function PageLeaveReinstall
  ${NSD_GetState} $R2 $R1

  ; If migrating from Wix, always uninstall
  ${If} $WixMode = 1
    Goto reinst_uninstall
  ${EndIf}

  ; In update mode, always proceeds without uninstalling
  ${If} $UpdateMode = 1
    Goto reinst_done
  ${EndIf}

  ; $R0 holds whether same(0)/upgrading(1)/downgrading(-1) version
  ; $R1 holds the radio buttons state:
  ;   1 => first choice was selected
  ;   0 => second choice was selected
  ${If} $R0 = 0 ; Same version, proceed
    ${If} $R1 = 1              ; User chose to add/reinstall
      Goto reinst_done
    ${Else}                    ; User chose to uninstall
      Goto reinst_uninstall
    ${EndIf}
  ${ElseIf} $R0 = 1 ; Upgrading
    ${If} $R1 = 1              ; User chose to uninstall
      Goto reinst_uninstall
    ${Else}
      Goto reinst_done         ; User chose NOT to uninstall
    ${EndIf}
  ${ElseIf} $R0 = -1 ; Downgrading
    ${If} $R1 = 1              ; User chose to uninstall
      Goto reinst_uninstall
    ${Else}
      Goto reinst_done         ; User chose NOT to uninstall
    ${EndIf}
  ${EndIf}

  reinst_uninstall:
    HideWindow
    ClearErrors

    ${If} $WixMode = 1
      ReadRegStr $R1 HKLM "$R6" "UninstallString"
      ExecWait '$R1' $0
    ${Else}
      ReadRegStr $4 SHCTX "${MANUPRODUCTKEY}" ""
      ReadRegStr $R1 SHCTX "${UNINSTKEY}" "UninstallString"
      ${IfThen} $UpdateMode = 1 ${|} StrCpy $R1 "$R1 /UPDATE" ${|} ; append /UPDATE
      ${IfThen} $PassiveMode = 1 ${|} StrCpy $R1 "$R1 /P" ${|} ; append /P
      StrCpy $R1 "$R1 _?=$4" ; append uninstall directory
      ExecWait '$R1' $0
    ${EndIf}

    BringToFront

    ${IfThen} ${Errors} ${|} StrCpy $0 2 ${|} ; ExecWait failed, set fake exit code

    ${If} $0 <> 0
    ${OrIf} ${FileExists} "$INSTDIR\${MAINBINARYNAME}.exe"
      ; User cancelled wix uninstaller? return to select un/reinstall page
      ${If} $WixMode = 1
      ${AndIf} $0 = 1602
        Abort
      ${EndIf}

      ; User cancelled NSIS uninstaller? return to select un/reinstall page
      ${If} $0 = 1
        Abort
      ${EndIf}

      ; Other errors? show generic error message and return to select un/reinstall page
      MessageBox MB_ICONEXCLAMATION "$(unableToUninstall)"
      Abort
    ${EndIf}

    ; The NSIS uninstaller was run in place (`_?=`), so it cannot delete itself
    ; and the install directory, clean them up here once the uninstall succeeded
    ; https://nsis.sourceforge.io/Docs/Chapter3.html#:~:text=path%20contains%20spaces.-,3.2.3%20Examples,-installer.exe%20/NCRC
    ${If} $WixMode = 0
    ${AndIf} $4 != ""
      Delete "$4\uninstall.exe"
      RMDir "$4"
    ${EndIf}
  reinst_done:
FunctionEnd

; [pluckr] 安装选项页（见文件开头第 6 条）：代替原来的「选择组件」「选择安装位置」两页
Page custom PkOptionsShow PkOptionsLeave

; 6. Start menu shortcut page
Var AppStartMenuFolder
!if "${STARTMENUFOLDER}" != ""
  !define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
  !define MUI_STARTMENUPAGE_DEFAULTFOLDER "${STARTMENUFOLDER}"
!else
  !define MUI_PAGE_CUSTOMFUNCTION_PRE Skip
!endif
!insertmacro MUI_PAGE_STARTMENU Application $AppStartMenuFolder

; 7. Installation page
; [pluckr] 进度页换成和安装选项页一样的样子（PkInstShow）
!define MUI_PAGE_CUSTOMFUNCTION_SHOW PkInstShow
!insertmacro MUI_PAGE_INSTFILES

; 8. Finish page
; [pluckr] 装完自动跳到完成页（原文这里有 !define MUI_FINISHPAGE_NOAUTOCLOSE）；
; 完成页是自己画的（PkFinishShow）：「创建桌面快捷方式」勾选框 +「启动 Pluckr」「关闭」两个按钮
Page custom PkFinishShow PkFinishLeave
; 装完自动从进度页跳到完成页（原来由 MUI_PAGE_FINISH 的宏定义）
AutoCloseWindow true
!define MUI_CUSTOMFUNCTION_ABORT PkOnAbort

Function RunMainBinary
  nsis_tauri_utils::RunAsUser "$INSTDIR\${MAINBINARYNAME}.exe" ""
FunctionEnd

; Uninstaller Pages
; [pluckr] 卸载和安装界面同一个样子：确认（「删除应用数据」）→ 正在卸载 → 卸载完成，代码在「[pluckr] 安装界面」一节。
; 原来是 MUI_UNPAGE_CONFIRM + 在它上面临时加的「删除应用数据」勾选框（un.ConfirmShow）
Var DeleteAppDataCheckbox
Var DeleteAppDataCheckboxState
UninstPage custom un.PkConfirmShow un.PkConfirmLeave

; 2. Uninstalling Page
!define MUI_PAGE_CUSTOMFUNCTION_SHOW un.PkInstShow
!insertmacro MUI_UNPAGE_INSTFILES

; 3. 卸载完成
UninstPage custom un.PkDoneShow
!define MUI_CUSTOMFUNCTION_UNABORT un.PkOnAbort

;Languages
; PageReinstall reads the misspelled `choowHowToInstall` as a fallback, and makensis warns
; about a language string that is read but never set, so default it to an empty string for
; every language. This runs before the language files are included, so a custom language
; file that only defines the old spelling overrides the default and the fallback shows its
; text. `0` as the language id means the language inserted right above.
; TODO: remove the `choowHowToInstall` fallback in a future major version
{{#each languages}}
!insertmacro MUI_LANGUAGE "{{this}}"
LangString choowHowToInstall 0 ""
{{/each}}
!insertmacro MUI_RESERVEFILE_LANGDLL
{{#each language_files}}
  !include "{{this}}"
{{/each}}

; [pluckr] 界面语言按 Windows 的显示语言定：主语言是中文（简体、繁体都算）用简体中文，否则英文，
; 和软件自己的规则一样（src-tauri/src/i18n.rs 的 detect）。不用 NSIS 自带的挑法（繁体系统会落到英文）；
; 卸载时也不用原来的 MUI_UNGETLANGUAGE（安装时没存过语言，它会弹一个选语言的框）
!macro PluckrPickLanguage
  Push $0
  System::Call 'kernel32::GetUserDefaultUILanguage() i .r0'
  IntOp $0 $0 & 0x3FF
  ${If} $0 = 4
    StrCpy $LANGUAGE ${LANG_SIMPCHINESE}
  ${Else}
    StrCpy $LANGUAGE ${LANG_ENGLISH}
  ${EndIf}
  Pop $0
!macroend

; [pluckr] 已经装着（记着的位置里还有主程序）就只能覆盖原来那份：换个位置再装一份的话，旧的那份和指向它的 Everything 服务
; 没有卸载入口，会一直留着。要换位置先卸载。照 Inno Setup 的 DisableDirPage=auto（VS Code 等用它，已经装过时不再问位置）
Function PluckrKeepLocation
  StrCpy $PluckrLocked 0
  ReadRegStr $4 SHCTX "${MANUPRODUCTKEY}" ""
  ${If} $4 != ""
  ${AndIf} ${FileExists} "$4\${MAINBINARYNAME}.exe"
    StrCpy $INSTDIR $4
    StrCpy $PluckrLocked 1
  ${EndIf}
FunctionEnd

Function .onInit
  !insertmacro PluckrPickLanguage
  ${GetOptions} $CMDLINE "/P" $PassiveMode
  ${IfNot} ${Errors}
    StrCpy $PassiveMode 1
  ${EndIf}

  ${GetOptions} $CMDLINE "/NS" $NoShortcutMode
  ${IfNot} ${Errors}
    StrCpy $NoShortcutMode 1
  ${EndIf}

  ${GetOptions} $CMDLINE "/UPDATE" $UpdateMode
  ${IfNot} ${Errors}
    StrCpy $UpdateMode 1
  ${EndIf}

  !if "${DISPLAYLANGUAGESELECTOR}" == "true"
    !insertmacro MUI_LANGDLL_DISPLAY
  !endif

  !insertmacro SetContext

  ; [pluckr] 覆盖安装：上次没勾文件搜索的，这次默认也不勾
  Call PluckrRestoreComponents

  ${If} $INSTDIR == "${PLACEHOLDER_INSTALL_DIR}"
    ; Set default install location
    !if "${INSTALLMODE}" == "perMachine"
      ${If} ${RunningX64}
        !if "${ARCH}" == "x64"
          StrCpy $INSTDIR "$PROGRAMFILES64\${PRODUCTNAME}"
        !else if "${ARCH}" == "arm64"
          StrCpy $INSTDIR "$PROGRAMFILES64\${PRODUCTNAME}"
        !else
          StrCpy $INSTDIR "$PROGRAMFILES\${PRODUCTNAME}"
        !endif
      ${Else}
        StrCpy $INSTDIR "$PROGRAMFILES\${PRODUCTNAME}"
      ${EndIf}
    !else if "${INSTALLMODE}" == "currentUser"
      StrCpy $INSTDIR "$LOCALAPPDATA\${PRODUCTNAME}"
    !endif

    Call RestorePreviousInstallLocation
  ${EndIf}

  ; [pluckr] 已经装着就用原来的位置，命令行的 /D= 也不例外
  Call PluckrKeepLocation

  !if "${INSTALLMODE}" == "both"
    !insertmacro MULTIUSER_INIT
  !endif

  ; Abort downgrades if they are disabled, in the modes that skip the reinstall page choice:
  ; silent, passive and update
  !if "${ALLOWDOWNGRADES}" == "false"
  ${If} ${Silent}
  ${OrIf} $PassiveMode = 1
  ${OrIf} $UpdateMode = 1
    ; Compare with the same installation the reinstall page would: a WiX one first
    Call FindWixInstall
    ${If} $R6 != ""
      ReadRegStr $R0 HKLM "$R6" "DisplayVersion"
    ${Else}
      ReadRegStr $R0 SHCTX "${UNINSTKEY}" "DisplayVersion"
    ${EndIf}
    nsis_tauri_utils::SemverCompare "${VERSION}" $R0
    Pop $R0
    ; If downgrading
    ${If} $R0 = -1
      ${If} ${Silent}
        System::Call 'kernel32::AttachConsole(i -1)i.r0'
        ${If} $0 <> 0
          System::Call 'kernel32::GetStdHandle(i -11)i.r0'
          System::call 'kernel32::SetConsoleTextAttribute(i r0, i 0x0004)' ; set red color
          FileWrite $0 "$(silentDowngrades)"
        ${EndIf}
      ${Else}
        MessageBox MB_ICONSTOP "$(silentDowngrades)"
      ${EndIf}
      Abort
    ${EndIf}
  ${EndIf}
  !endif
FunctionEnd

; [pluckr] 名字前加 -：不在选择组件页上显示
Section -WebView2
  ; Check if Webview2 is already installed and skip this section
  ${If} ${RunningX64}
    ReadRegStr $4 HKLM "SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\${WEBVIEW2APPGUID}" "pv"
  ${Else}
    ReadRegStr $4 HKLM "SOFTWARE\Microsoft\EdgeUpdate\Clients\${WEBVIEW2APPGUID}" "pv"
  ${EndIf}
  ${If} $4 == ""
    ReadRegStr $4 HKCU "SOFTWARE\Microsoft\EdgeUpdate\Clients\${WEBVIEW2APPGUID}" "pv"
  ${EndIf}

  ${If} $4 == ""
    ; Webview2 installation
    ;
    ; Skip if updating
    ${If} $UpdateMode <> 1
      !if "${INSTALLWEBVIEW2MODE}" == "downloadBootstrapper"
        Delete "$TEMP\MicrosoftEdgeWebview2Setup.exe"
        DetailPrint "$(webview2Downloading)"
        NSISdl::download "https://go.microsoft.com/fwlink/p/?LinkId=2124703" "$TEMP\MicrosoftEdgeWebview2Setup.exe"
        Pop $0
        ${If} $0 == "success"
          DetailPrint "$(webview2DownloadSuccess)"
        ${Else}
          DetailPrint "$(webview2DownloadError)"
          Abort "$(webview2AbortError)"
        ${EndIf}
        StrCpy $6 "$TEMP\MicrosoftEdgeWebview2Setup.exe"
        Goto install_webview2
      !endif

      !if "${INSTALLWEBVIEW2MODE}" == "embedBootstrapper"
        Delete "$TEMP\MicrosoftEdgeWebview2Setup.exe"
        File "/oname=$TEMP\MicrosoftEdgeWebview2Setup.exe" "${WEBVIEW2BOOTSTRAPPERPATH}"
        DetailPrint "$(installingWebview2)"
        StrCpy $6 "$TEMP\MicrosoftEdgeWebview2Setup.exe"
        Goto install_webview2
      !endif

      !if "${INSTALLWEBVIEW2MODE}" == "offlineInstaller"
        Delete "$TEMP\MicrosoftEdgeWebView2RuntimeInstaller.exe"
        File "/oname=$TEMP\MicrosoftEdgeWebView2RuntimeInstaller.exe" "${WEBVIEW2INSTALLERPATH}"
        DetailPrint "$(installingWebview2)"
        StrCpy $6 "$TEMP\MicrosoftEdgeWebView2RuntimeInstaller.exe"
        Goto install_webview2
      !endif

      Goto webview2_done

      install_webview2:
        DetailPrint "$(installingWebview2)"
        ; $6 holds the path to the webview2 installer
        ExecWait "$6 ${WEBVIEW2INSTALLERARGS} /install" $1
        ${If} $1 = 0
          DetailPrint "$(webview2InstallSuccess)"
        ${Else}
          DetailPrint "$(webview2InstallError)"
          Abort "$(webview2AbortError)"
        ${EndIf}
      webview2_done:
    ${EndIf}
  ${Else}
    !if "${MINIMUMWEBVIEW2VERSION}" != ""
      ${VersionCompare} "${MINIMUMWEBVIEW2VERSION}" "$4" $R0
      ${If} $R0 = 1
        update_webview:
          DetailPrint "$(installingWebview2)"
          ${If} ${RunningX64}
            ReadRegStr $R1 HKLM "SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate" "path"
          ${Else}
            ReadRegStr $R1 HKLM "SOFTWARE\Microsoft\EdgeUpdate" "path"
          ${EndIf}
          ${If} $R1 == ""
            ReadRegStr $R1 HKCU "SOFTWARE\Microsoft\EdgeUpdate" "path"
          ${EndIf}
          ${If} $R1 != ""
            ; Chromium updater docs: https://source.chromium.org/chromium/chromium/src/+/main:docs/updater/user_manual.md
            ; Modified from "HKEY_LOCAL_MACHINE\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Microsoft EdgeWebView\ModifyPath"
            ExecWait `"$R1" /install appguid=${WEBVIEW2APPGUID}&needsadmin=true` $1
            ${If} $1 = 0
              DetailPrint "$(webview2InstallSuccess)"
            ${Else}
              MessageBox MB_ICONEXCLAMATION|MB_ABORTRETRYIGNORE "$(webview2InstallError)" IDIGNORE ignore IDRETRY update_webview
              Quit
              ignore:
            ${EndIf}
          ${EndIf}
      ${EndIf}
    !endif
  ${EndIf}
SectionEnd

; [pluckr] 有名字（显示在选择组件页上）、不能取消；原文是 Section Install
Section "${PRODUCTNAME}" SecMain
  SectionIn RO
  SetOutPath $INSTDIR

  !ifmacrodef NSIS_HOOK_PREINSTALL
    !insertmacro NSIS_HOOK_PREINSTALL
  !endif

  !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"

  ; Copy main executable
  File "${MAINBINARYSRCPATH}"

  ; Copy resources
  {{#each resources_dirs}}
    CreateDirectory "$INSTDIR\\{{this}}"
  {{/each}}
  {{#each resources}}
    File /a "/oname={{this.[1]}}" "{{no-escape @key}}"
  {{/each}}

  ; Copy external binaries
  {{#each binaries}}
    File /a "/oname={{this}}" "{{no-escape @key}}"
  {{/each}}

  ; Create file associations
  {{#each file_associations as |association| ~}}
    {{#each association.ext as |ext| ~}}
       !insertmacro APP_ASSOCIATE "{{ext}}" "{{or association.name ext}}" "{{association-description association.description ext}}" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\",0" "Open with ${PRODUCTNAME}" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\" $\"%1$\""
    {{/each}}
  {{/each}}

  ; Register deep links
  {{#each deep_link_protocols as |protocol| ~}}
    WriteRegStr SHCTX "Software\Classes\\{{protocol}}" "URL Protocol" ""
    WriteRegStr SHCTX "Software\Classes\\{{protocol}}" "" "URL:${BUNDLEID} protocol"
    WriteRegStr SHCTX "Software\Classes\\{{protocol}}\DefaultIcon" "" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\",0"
    WriteRegStr SHCTX "Software\Classes\\{{protocol}}\shell\open\command" "" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\" $\"%1$\""
  {{/each}}

  ; Create uninstaller
  WriteUninstaller "$INSTDIR\uninstall.exe"

  ; Save $INSTDIR in registry for future installations
  WriteRegStr SHCTX "${MANUPRODUCTKEY}" "" $INSTDIR

  !if "${INSTALLMODE}" == "both"
    ; Save install mode to be selected by default for the next installation such as updating
    ; or when uninstalling
    WriteRegStr SHCTX "${UNINSTKEY}" $MultiUser.InstallMode 1
  !endif

  ; Remove old main binary if it doesn't match new main binary name
  ReadRegStr $OldMainBinaryName SHCTX "${UNINSTKEY}" "MainBinaryName"
  ${If} $OldMainBinaryName != ""
  ${AndIf} $OldMainBinaryName != "${MAINBINARYNAME}.exe"
    Delete "$INSTDIR\$OldMainBinaryName"
  ${EndIf}

  ; Save current MAINBINARYNAME for future updates
  WriteRegStr SHCTX "${UNINSTKEY}" "MainBinaryName" "${MAINBINARYNAME}.exe"

  ; Registry information for add/remove programs
  WriteRegStr SHCTX "${UNINSTKEY}" "DisplayName" "${PRODUCTNAME}"
  WriteRegStr SHCTX "${UNINSTKEY}" "DisplayIcon" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\""
  WriteRegStr SHCTX "${UNINSTKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr SHCTX "${UNINSTKEY}" "Publisher" "${MANUFACTURER}"
  WriteRegStr SHCTX "${UNINSTKEY}" "InstallLocation" "$\"$INSTDIR$\""
  WriteRegStr SHCTX "${UNINSTKEY}" "UninstallString" "$\"$INSTDIR\uninstall.exe$\""
  WriteRegDWORD SHCTX "${UNINSTKEY}" "NoModify" "1"
  WriteRegDWORD SHCTX "${UNINSTKEY}" "NoRepair" "1"

  ${GetSize} "$INSTDIR" "/M=uninstall.exe /S=0K /G=0" $0 $1 $2
  IntOp $0 $0 + ${ESTIMATEDSIZE}
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD SHCTX "${UNINSTKEY}" "EstimatedSize" "$0"

  !if "${HOMEPAGE}" != ""
    WriteRegStr SHCTX "${UNINSTKEY}" "URLInfoAbout" "${HOMEPAGE}"
    WriteRegStr SHCTX "${UNINSTKEY}" "URLUpdateInfo" "${HOMEPAGE}"
    WriteRegStr SHCTX "${UNINSTKEY}" "HelpLink" "${HOMEPAGE}"
  !endif

  ; Create start menu shortcut
  !insertmacro MUI_STARTMENU_WRITE_BEGIN Application
    Call CreateOrUpdateStartMenuShortcut
  !insertmacro MUI_STARTMENU_WRITE_END

  ; Create desktop shortcut for silent and passive installers
  ; because finish page will be skipped
  ${If} $PassiveMode = 1
  ${OrIf} ${Silent}
    Call CreateOrUpdateDesktopShortcut
  ${EndIf}

  !ifmacrodef NSIS_HOOK_POSTINSTALL
    !insertmacro NSIS_HOOK_POSTINSTALL
  !endif

  ; Auto close this page for passive mode
  ${If} $PassiveMode = 1
    SetAutoClose true
  ${EndIf}
SectionEnd

; [pluckr] 文件搜索组件（见文件开头第 5 条）：装 Everything 服务、记下选了（hooks.nsh 的 PluckrFileSearchInstall）
LangString pluckrFileSearch ${LANG_ENGLISH} "File search (Everything)"
LangString pluckrFileSearch ${LANG_SIMPCHINESE} "文件搜索（Everything）"
LangString pluckrFileSearchDesc ${LANG_ENGLISH} "Search files and folders on this PC by name. Runs the Everything service in the background."
LangString pluckrFileSearchDesc ${LANG_SIMPCHINESE} "按名称搜索本机的文件和文件夹。在后台运行 Everything 服务。"
LangString pluckrStopFailed ${LANG_ENGLISH} "Couldn't stop the file search (Everything) background service, so setup can't continue. Restart your PC and try again."
LangString pluckrStopFailed ${LANG_SIMPCHINESE} "无法停止文件搜索（Everything）的后台服务，安装无法继续。请重新启动电脑后再试。"
LangString pluckrNotProgramFiles ${LANG_ENGLISH} "The installation folder isn't in Program Files, so the file search service wasn't installed. To use file search, install Pluckr to Program Files."
LangString pluckrNotProgramFiles ${LANG_SIMPCHINESE} "安装位置不在 Program Files 中，未安装文件搜索服务。如需使用文件搜索，请将 Pluckr 安装到 Program Files。"
Section "$(pluckrFileSearch)" SecFileSearch
  !insertmacro PluckrFileSearchInstall
SectionEnd


; 上次没勾文件搜索的，这次默认也不勾（.onInit 调；要用上面这一节的编号，所以写在这里）
Function PluckrRestoreComponents
  !insertmacro PluckrLastChoice $0
  ${If} $0 = 0
    SectionSetFlags ${SecFileSearch} 0
  ${EndIf}
FunctionEnd

; ---------------------------------------------------------------------------
; [pluckr] 安装界面（见文件开头第 6 条；照 PowerToys 安装程序的 WiX 自定义主题）
; 三页都把页面窗口拉高盖住原来的页眉（白底），底部按钮栏保留系统灰底；控件全是 Windows 原生的，跟系统缩放。
; 位置按 96 DPI 的像素写，PkPx 按窗口当前的 DPI 换算（安装程序是 PerMonitorV2）。
!include Sections.nsh
!include nsDialogs.nsh

LangString pkFont ${LANG_ENGLISH} "Segoe UI"
LangString pkFont ${LANG_SIMPCHINESE} "Microsoft YaHei UI"
LangString pkVersion ${LANG_ENGLISH} "Version ${VERSION}"
LangString pkVersion ${LANG_SIMPCHINESE} "版本 ${VERSION}"
LangString pkTagline ${LANG_ENGLISH} "Pluck it. Right here. Text selection tools for Windows."
LangString pkTagline ${LANG_SIMPCHINESE} "选中即摘，轻拨直达。Windows 上的划词工具。"
LangString pkLocation ${LANG_ENGLISH} "Install location"
LangString pkLocation ${LANG_SIMPCHINESE} "安装位置"
LangString pkBrowse ${LANG_ENGLISH} "Browse…"
LangString pkBrowse ${LANG_SIMPCHINESE} "浏览…"
LangString pkFileSearchHint ${LANG_ENGLISH} "Search files and folders on this PC by name. Runs the Everything service in the background"
LangString pkFileSearchHint ${LANG_SIMPCHINESE} "按名称搜索本机的文件和文件夹，在后台运行 Everything 服务"
LangString pkInstall ${LANG_ENGLISH} "Install"
LangString pkInstall ${LANG_SIMPCHINESE} "安装"
LangString pkClose ${LANG_ENGLISH} "Close"
LangString pkClose ${LANG_SIMPCHINESE} "关闭"
LangString pkInstalling ${LANG_ENGLISH} "Installing…"
LangString pkInstalling ${LANG_SIMPCHINESE} "正在安装…"
LangString pkDone ${LANG_ENGLISH} "Installation complete"
LangString pkDone ${LANG_SIMPCHINESE} "安装完成"
LangString pkHint ${LANG_ENGLISH} "Select text, then press the mouse Back button to open the panel next to the pointer."
LangString pkHint ${LANG_SIMPCHINESE} "选中文字后按鼠标后退键，即可在鼠标旁打开面板。"
LangString pkLaunch ${LANG_ENGLISH} "Launch ${PRODUCTNAME}"
LangString pkLaunch ${LANG_SIMPCHINESE} "启动 ${PRODUCTNAME}"
LangString pkUninstall ${LANG_ENGLISH} "Uninstall"
LangString pkUninstall ${LANG_SIMPCHINESE} "卸载"
LangString pkUninstallLead ${LANG_ENGLISH} "${PRODUCTNAME} will be removed from this PC."
LangString pkUninstallLead ${LANG_SIMPCHINESE} "将从这台电脑上卸载 ${PRODUCTNAME}。"
LangString pkDeleteDataHint ${LANG_ENGLISH} "Also deletes settings, imported plugins and plugin data, including notes"
LangString pkDeleteDataHint ${LANG_SIMPCHINESE} "同时删除设置、导入的插件和插件数据（包括备忘录）"
LangString pkUninstalling ${LANG_ENGLISH} "Uninstalling…"
LangString pkUninstalling ${LANG_SIMPCHINESE} "正在卸载…"
LangString pkUninstalled ${LANG_ENGLISH} "Uninstall complete"
LangString pkUninstalled ${LANG_SIMPCHINESE} "卸载完成"
LangString pkUninstalledHint ${LANG_ENGLISH} "${PRODUCTNAME} has been removed from this PC."
LangString pkUninstalledHint ${LANG_SIMPCHINESE} "${PRODUCTNAME} 已从这台电脑上卸载。"
LangString pkBadFolder ${LANG_ENGLISH} "Choose a valid install location, such as C:\Program Files\${PRODUCTNAME}."
LangString pkBadFolder ${LANG_SIMPCHINESE} "请选择有效的安装位置，例如 C:\Program Files\${PRODUCTNAME}。"

Var PkPage        ; 当前页面窗口
Var PkW96         ; 页面宽，按 96 DPI 的像素
Var PkFontN       ; 正文
Var PkFontTitle   ; 软件名
Var PkFontBig     ; 「正在安装…」「安装完成」
Var PkDirEdit
Var PkFileSearchBox
Var PkDesktopBox
Var PkFinished

; 96 DPI 的像素 → 当前 DPI 的像素
!macro PkPx OUT PX
  System::Call 'user32::GetDpiForWindow(p $HWNDPARENT)i.s'
  Pop ${OUT}
  IntOp ${OUT} ${OUT} * ${PX}
  IntOp ${OUT} ${OUT} / 96
!macroend

!macro PkHide PARENT ID
  GetDlgItem $0 ${PARENT} ${ID}
  ShowWindow $0 ${SW_HIDE}
!macroend

; 建一个控件放进 $PkPage，句柄在 $R0。MODE：nsd = nsDialogs 页面（能用 ${NSD_OnClick}），raw = NSIS 自己的页面（进度页）。
; COLOR：字的颜色（白底），- = 不设（输入框、按钮）
!macro PkCtl MODE CLASS STYLE EX X Y W H TEXT FONT COLOR
  !insertmacro PkPx $R1 ${X}
  !insertmacro PkPx $R2 ${Y}
  !insertmacro PkPx $R3 ${W}
  !insertmacro PkPx $R4 ${H}
  !if "${MODE}" == "nsd"
    nsDialogs::CreateControl "${CLASS}" ${STYLE} ${EX} $R1 $R2 $R3 $R4 "${TEXT}"
    Pop $R0
  !else
    System::Call 'user32::CreateWindowExW(i ${EX}, w "${CLASS}", w "${TEXT}", i ${STYLE}, i R1, i R2, i R3, i R4, p $PkPage, p 0, p 0, p 0)p.R0'
  !endif
  SendMessage $R0 ${WM_SETFONT} ${FONT} 1
  !if "${COLOR}" != "-"
    SetCtlColors $R0 ${COLOR} FFFFFF
  !endif
!macroend

; 页面左上角：软件图标（安装包自己的图标资源 103，48 像素）、名称、版本
!macro PkHeader MODE
  System::Call 'user32::GetDpiForWindow(p $HWNDPARENT)i.r0'
  IntOp $0 $0 * 48
  IntOp $0 $0 / 96
  System::Call 'kernel32::GetModuleHandleW(p 0)p.r1'
  System::Call 'user32::LoadImageW(p r1, p 103, i 1, i r0, i r0, i 0)p.r2'
  !insertmacro PkCtl ${MODE} STATIC 0x50000803 0 24 22 48 48 "" $PkFontN 1A1A1A
  SendMessage $R0 0x172 1 $2   ; STM_SETIMAGE, IMAGE_ICON
  !insertmacro PkCtl ${MODE} STATIC 0x50000080 0 84 22 300 30 "${PRODUCTNAME}" $PkFontTitle 1A1A1A
  !insertmacro PkCtl ${MODE} STATIC 0x50000080 0 84 54 300 18 "$(pkVersion)" $PkFontN 5C5C5C
!macroend

; 安装和卸载程序共用的三个函数（卸载程序只能调 un. 开头的函数，所以用宏各生成一份）
!macro PkUiFunctions UN BUSY
Function ${UN}PkFonts
  ${If} $PkFontN == ""
    CreateFont $PkFontN "$(pkFont)" 9
    CreateFont $PkFontTitle "$(pkFont)" 14 600
    CreateFont $PkFontBig "$(pkFont)" 11 600
  ${EndIf}
FunctionEnd

; 去掉最大化按钮、藏起原来的页眉和商标文字、页面盖住页眉、按钮换字体；算出 $PkW96
Function ${UN}PkChrome
  System::Call 'user32::GetWindowLongW(p $HWNDPARENT, i -16)i.r0'
  IntOp $0 $0 & 0xFFFEFFFF
  System::Call 'user32::SetWindowLongW(p $HWNDPARENT, i -16, i r0)'
  System::Call 'user32::SetWindowPos(p $HWNDPARENT, p 0, i 0, i 0, i 0, i 0, i 0x37)'
  !insertmacro PkHide $HWNDPARENT 1034
  !insertmacro PkHide $HWNDPARENT 1035
  !insertmacro PkHide $HWNDPARENT 1036
  !insertmacro PkHide $HWNDPARENT 1037
  !insertmacro PkHide $HWNDPARENT 1038
  !insertmacro PkHide $HWNDPARENT 1039
  !insertmacro PkHide $HWNDPARENT 1028
  !insertmacro PkHide $HWNDPARENT 1256
  ; 按钮的上沿（换成主窗口客户区坐标）和客户区宽
  GetDlgItem $0 $HWNDPARENT 1
  System::Call '*(i,i,i,i)p.r1'
  System::Call 'user32::GetWindowRect(p r0, p r1)'
  System::Call 'user32::MapWindowPoints(p 0, p $HWNDPARENT, p r1, i 2)'
  System::Call '*$1(i,i.r2,i,i)'
  System::Call 'user32::GetClientRect(p $HWNDPARENT, p r1)'
  System::Call '*$1(i,i,i.r3,i)'
  System::Free $1
  !insertmacro PkPx $4 12
  IntOp $2 $2 - $4
  System::Call 'user32::SetWindowPos(p $PkPage, p 0, i 0, i 0, i r3, i r2, i 0x14)'
  SetCtlColors $PkPage "" FFFFFF
  System::Call 'user32::GetDpiForWindow(p $HWNDPARENT)i.r4'
  IntOp $PkW96 $3 * 96
  IntOp $PkW96 $PkW96 / $4
  GetDlgItem $0 $HWNDPARENT 1
  SendMessage $0 ${WM_SETFONT} $PkFontN 1
  GetDlgItem $0 $HWNDPARENT 2
  SendMessage $0 ${WM_SETFONT} $PkFontN 1
  !insertmacro PkHide $HWNDPARENT 3
FunctionEnd

; 正在安装 / 正在卸载：还是 NSIS 的进度页，藏起「显示细节」和明细列表，进度条、当前步骤挪到「正在安装…」下面
Function ${UN}PkInstShow
  Call ${UN}PkFonts
  FindWindow $PkPage "#32770" "" $HWNDPARENT
  Call ${UN}PkChrome
  !insertmacro PkHeader raw
  !insertmacro PkHide $PkPage 1027
  !insertmacro PkHide $PkPage 1016
  IntOp $R5 $PkW96 - 48
  !insertmacro PkCtl raw STATIC 0x50000080 0 24 104 $R5 24 "${BUSY}" $PkFontBig 1A1A1A
  !insertmacro PkPx $R1 24
  !insertmacro PkPx $R2 136
  !insertmacro PkPx $R3 $R5
  !insertmacro PkPx $R4 6
  ; 进度条：Windows 11 的系统样式是绿色，改成去掉主题的扁平条，颜色用软件的强调色 #2563eb（theme.css 的 --pk-accent）
  GetDlgItem $0 $PkPage 1004
  System::Call 'uxtheme::SetWindowTheme(p r0, w " ", w " ")'
  System::Call 'user32::GetWindowLongW(p r0, i -20)i.r1'
  IntOp $1 $1 & 0xFFFDFDFF
  System::Call 'user32::SetWindowLongW(p r0, i -20, i r1)'
  System::Call 'user32::GetWindowLongW(p r0, i -16)i.r1'
  IntOp $1 $1 & 0xFF7FFFFF
  IntOp $1 $1 | 1
  System::Call 'user32::SetWindowLongW(p r0, i -16, i r1)'
  SendMessage $0 0x409 0 0xEB6325
  SendMessage $0 0x2001 0 0xE5E5E5
  !insertmacro PkPx $R4 4
  System::Call 'user32::SetWindowPos(p r0, p 0, i R1, i R2, i R3, i R4, i 0x34)'
  !insertmacro PkPx $R2 150
  !insertmacro PkPx $R4 20
  GetDlgItem $0 $PkPage 1006
  SendMessage $0 ${WM_SETFONT} $PkFontN 1
  SetCtlColors $0 5C5C5C FFFFFF
  System::Call 'user32::SetWindowPos(p r0, p 0, i R1, i R2, i R3, i R4, i 0x14)'
  ; 进度页只留「取消」
  !insertmacro PkHide $HWNDPARENT 1
FunctionEnd
!macroend
!insertmacro PkUiFunctions "" "$(pkInstalling)"
!insertmacro PkUiFunctions "un." "$(pkUninstalling)"

; ① 安装选项：安装位置 + 文件搜索
Function PkOptionsShow
  ${If} $PassiveMode = 1
    Abort
  ${EndIf}
  Call PkFonts
  nsDialogs::Create 1018
  Pop $PkPage
  Call PkChrome
  !insertmacro PkHeader nsd
  IntOp $R5 $PkW96 - 48
  !insertmacro PkCtl nsd STATIC 0x50000080 0 24 88 $R5 20 "$(pkTagline)" $PkFontN 1A1A1A
  !insertmacro PkCtl nsd STATIC 0x50000080 0 24 124 $R5 18 "$(pkLocation)" $PkFontN 1A1A1A
  IntOp $R6 $R5 - 84
  !insertmacro PkCtl nsd EDIT 0x50010080 0x200 24 145 $R6 26 "$INSTDIR" $PkFontN -
  StrCpy $PkDirEdit $R0
  IntOp $R7 $PkW96 - 98
  !insertmacro PkCtl nsd BUTTON 0x50010000 0 $R7 144 74 28 "$(pkBrowse)" $PkFontN -
  ${NSD_OnClick} $R0 PkBrowse
  ${If} $PluckrLocked = 1
    SendMessage $PkDirEdit ${EM_SETREADONLY} 1 0
    EnableWindow $R0 0
  ${EndIf}
  !insertmacro PkCtl nsd BUTTON 0x50010003 0 24 188 $R5 20 "$(pluckrFileSearch)" $PkFontN 1A1A1A
  StrCpy $PkFileSearchBox $R0
  SectionGetFlags ${SecFileSearch} $0
  IntOp $0 $0 & ${SF_SELECTED}
  ${If} $0 <> 0
    ${NSD_Check} $PkFileSearchBox
  ${EndIf}
  IntOp $R6 $R5 - 20
  !insertmacro PkCtl nsd STATIC 0x50000080 0 44 209 $R6 36 "$(pkFileSearchHint)" $PkFontN 5C5C5C
  GetDlgItem $0 $HWNDPARENT 1
  SendMessage $0 ${WM_SETTEXT} 0 "STR:$(pkInstall)"
  GetDlgItem $0 $HWNDPARENT 2
  SendMessage $0 ${WM_SETTEXT} 0 "STR:$(pkClose)"
  nsDialogs::Show
FunctionEnd

; 浏览：选的文件夹后面补上软件名（照 NSIS 自带目录页的做法：选 D:\Apps 装到 D:\Apps\Pluckr）
Function PkBrowse
  Pop $0
  ${NSD_GetText} $PkDirEdit $0
  nsDialogs::SelectFolderDialog "$(pkLocation)" "$0"
  Pop $0
  ${If} $0 != error
  ${AndIf} $0 != ""
    StrLen $1 "${PRODUCTNAME}"
    IntOp $1 0 - $1
    StrCpy $2 $0 "" $1
    ${If} $2 != "${PRODUCTNAME}"
      StrCpy $3 $0 "" -1
      ${If} $3 == "\"
        StrCpy $0 "$0${PRODUCTNAME}"
      ${Else}
        StrCpy $0 "$0\${PRODUCTNAME}"
      ${EndIf}
    ${EndIf}
    ${NSD_SetText} $PkDirEdit $0
  ${EndIf}
FunctionEnd

Function PkOptionsLeave
  ${NSD_GetText} $PkDirEdit $0
  ; 只认完整路径：盘符（C:\…）或网络路径（\\…）
  StrCpy $1 $0 2 1
  StrCpy $2 $0 2
  ${If} $1 != ":\"
  ${AndIf} $2 != "\\"
    MessageBox MB_ICONEXCLAMATION "$(pkBadFolder)"
    Abort
  ${EndIf}
  StrCpy $INSTDIR $0
  ${NSD_GetState} $PkFileSearchBox $1
  ${If} $1 = ${BST_CHECKED}
    SectionSetFlags ${SecFileSearch} ${SF_SELECTED}
  ${Else}
    SectionSetFlags ${SecFileSearch} 0
  ${EndIf}
FunctionEnd


; ③ 完成：「创建桌面快捷方式」+「启动 Pluckr」「关闭」
Function PkFinishShow
  ${If} $PassiveMode = 1
    Abort
  ${EndIf}
  StrCpy $PkFinished 1
  Call PkFonts
  nsDialogs::Create 1018
  Pop $PkPage
  Call PkChrome
  !insertmacro PkHeader nsd
  IntOp $R5 $PkW96 - 48
  !insertmacro PkCtl nsd STATIC 0x50000080 0 24 104 $R5 24 "$(pkDone)" $PkFontBig 1A1A1A
  !insertmacro PkCtl nsd STATIC 0x50000080 0 24 132 $R5 36 "$(pkHint)" $PkFontN 5C5C5C
  !insertmacro PkCtl nsd BUTTON 0x50010003 0 24 176 $R5 20 "$(createDesktop)" $PkFontN 1A1A1A
  StrCpy $PkDesktopBox $R0
  ${NSD_Check} $PkDesktopBox
  GetDlgItem $0 $HWNDPARENT 1
  SendMessage $0 ${WM_SETTEXT} 0 "STR:$(pkLaunch)"
  ShowWindow $0 ${SW_SHOW}
  ; 「启动 Pluckr」比原来的按钮宽：右边不动，往左加宽到 112 像素
  System::Call '*(i,i,i,i)p.r1'
  System::Call 'user32::GetWindowRect(p r0, p r1)'
  System::Call 'user32::MapWindowPoints(p 0, p $HWNDPARENT, p r1, i 2)'
  System::Call '*$1(i.r2,i.r3,i.r4,i.r5)'
  System::Free $1
  !insertmacro PkPx $6 112
  IntOp $7 $4 - $6
  IntOp $5 $5 - $3
  System::Call 'user32::SetWindowPos(p r0, p 0, i r7, i r3, i r6, i r5, i 0x14)'
  GetDlgItem $0 $HWNDPARENT 2
  SendMessage $0 ${WM_SETTEXT} 0 "STR:$(pkClose)"
  EnableWindow $0 1
  ; 装完后 NSIS 把标题栏的关闭按钮也禁用了，重新打开（点了和「关闭」一样）
  System::Call 'user32::GetSystemMenu(p $HWNDPARENT, i 0)p.r1'
  System::Call 'user32::EnableMenuItem(p r1, i 0xF060, i 0)'
  nsDialogs::Show
FunctionEnd

Function PkDesktopIfChecked
  ${NSD_GetState} $PkDesktopBox $0
  ${If} $0 = ${BST_CHECKED}
    Call CreateOrUpdateDesktopShortcut
  ${EndIf}
FunctionEnd

Function PkFinishLeave
  Call PkDesktopIfChecked
  Call RunMainBinary
FunctionEnd

; 完成页点「关闭」走的是取消：照样按勾选建快捷方式，退出码记为成功
Function PkOnAbort
  ${If} $PkFinished = 1
    Call PkDesktopIfChecked
    SetErrorLevel 0
  ${EndIf}
FunctionEnd

; 卸载 ①：确认，「删除应用数据」默认不勾
Function un.PkConfirmShow
  ${If} $PassiveMode = 1
    Abort
  ${EndIf}
  Call un.PkFonts
  nsDialogs::Create 1018
  Pop $PkPage
  Call un.PkChrome
  !insertmacro PkHeader nsd
  IntOp $R5 $PkW96 - 48
  !insertmacro PkCtl nsd STATIC 0x50000080 0 24 88 $R5 20 "$(pkUninstallLead)" $PkFontN 1A1A1A
  !insertmacro PkCtl nsd STATIC 0x50000080 0 24 124 $R5 18 "$(pkLocation)" $PkFontN 1A1A1A
  !insertmacro PkCtl nsd STATIC 0x50000080 0 24 145 $R5 20 "$INSTDIR" $PkFontN 5C5C5C
  !insertmacro PkCtl nsd BUTTON 0x50010003 0 24 188 $R5 20 "$(deleteAppData)" $PkFontN 1A1A1A
  StrCpy $DeleteAppDataCheckbox $R0
  IntOp $R6 $R5 - 20
  !insertmacro PkCtl nsd STATIC 0x50000080 0 44 209 $R6 36 "$(pkDeleteDataHint)" $PkFontN 5C5C5C
  GetDlgItem $0 $HWNDPARENT 1
  SendMessage $0 ${WM_SETTEXT} 0 "STR:$(pkUninstall)"
  nsDialogs::Show
FunctionEnd

Function un.PkConfirmLeave
  ${NSD_GetState} $DeleteAppDataCheckbox $DeleteAppDataCheckboxState
FunctionEnd

; 卸载 ③：完成，只有「关闭」（最后一页的「下一步」就是结束）
Function un.PkDoneShow
  ${If} $PassiveMode = 1
    Abort
  ${EndIf}
  StrCpy $PkFinished 1
  Call un.PkFonts
  nsDialogs::Create 1018
  Pop $PkPage
  Call un.PkChrome
  !insertmacro PkHeader nsd
  IntOp $R5 $PkW96 - 48
  !insertmacro PkCtl nsd STATIC 0x50000080 0 24 104 $R5 24 "$(pkUninstalled)" $PkFontBig 1A1A1A
  !insertmacro PkCtl nsd STATIC 0x50000080 0 24 132 $R5 36 "$(pkUninstalledHint)" $PkFontN 5C5C5C
  GetDlgItem $0 $HWNDPARENT 1
  SendMessage $0 ${WM_SETTEXT} 0 "STR:$(pkClose)"
  ShowWindow $0 ${SW_SHOW}
  ; 「取消」藏起来但保持可用，标题栏的 × 才点得动（点了走 un.PkOnAbort，和「关闭」一样）；「关闭」挪到它的位置（最右边）
  GetDlgItem $0 $HWNDPARENT 2
  EnableWindow $0 1
  ShowWindow $0 ${SW_HIDE}
  System::Call '*(i,i,i,i)p.r1'
  System::Call 'user32::GetWindowRect(p r0, p r1)'
  System::Call 'user32::MapWindowPoints(p 0, p $HWNDPARENT, p r1, i 2)'
  System::Call '*$1(i.r2,i.r3,i.r4,i.r5)'
  System::Free $1
  IntOp $4 $4 - $2
  IntOp $5 $5 - $3
  GetDlgItem $0 $HWNDPARENT 1
  System::Call 'user32::SetWindowPos(p r0, p 0, i r2, i r3, i r4, i r5, i 0x14)'
  System::Call 'user32::GetSystemMenu(p $HWNDPARENT, i 0)p.r1'
  System::Call 'user32::EnableMenuItem(p r1, i 0xF060, i 0)'
  nsDialogs::Show
FunctionEnd

Function un.PkOnAbort
  ${If} $PkFinished = 1
    SetErrorLevel 0
  ${EndIf}
FunctionEnd

Function .onInstSuccess
  ; Check for `/R` flag only in silent and passive installers because
  ; GUI installer has a toggle for the user to (re)start the app
  ${If} $PassiveMode = 1
  ${OrIf} ${Silent}
    ${GetOptions} $CMDLINE "/R" $R0
    ${IfNot} ${Errors}
      ${GetOptions} $CMDLINE "/ARGS" $R0
      nsis_tauri_utils::RunAsUser "$INSTDIR\${MAINBINARYNAME}.exe" "$R0"
    ${EndIf}
  ${EndIf}
FunctionEnd

Function un.onInit
  !insertmacro SetContext

  !if "${INSTALLMODE}" == "both"
    !insertmacro MULTIUSER_UNINIT
  !endif

  ; [pluckr] 原文是 !insertmacro MUI_UNGETLANGUAGE（见 PluckrPickLanguage）
  !insertmacro PluckrPickLanguage

  ${GetOptions} $CMDLINE "/P" $PassiveMode
  ${IfNot} ${Errors}
    StrCpy $PassiveMode 1
  ${EndIf}

  ${GetOptions} $CMDLINE "/UPDATE" $UpdateMode
  ${IfNot} ${Errors}
    StrCpy $UpdateMode 1
  ${EndIf}
FunctionEnd

Section Uninstall
  ; [pluckr] 卸载完自动从进度页跳到「卸载完成」页
  SetAutoClose true

  !ifmacrodef NSIS_HOOK_PREUNINSTALL
    !insertmacro NSIS_HOOK_PREUNINSTALL
  !endif

  !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"

  ; Delete the app directory and its content from disk
  ; Copy main executable
  Delete "$INSTDIR\${MAINBINARYNAME}.exe"

  ; Delete resources
  {{#each resources}}
    Delete "$INSTDIR\\{{this.[1]}}"
  {{/each}}

  ; Delete external binaries
  {{#each binaries}}
    Delete "$INSTDIR\\{{this}}"
  {{/each}}

  ; Delete app associations
  {{#each file_associations as |association| ~}}
    {{#each association.ext as |ext| ~}}
      !insertmacro APP_UNASSOCIATE "{{ext}}" "{{or association.name ext}}"
    {{/each}}
  {{/each}}

  ; Delete deep links
  {{#each deep_link_protocols as |protocol| ~}}
    ReadRegStr $R7 SHCTX "Software\Classes\\{{protocol}}\shell\open\command" ""
    ${If} $R7 == "$\"$INSTDIR\${MAINBINARYNAME}.exe$\" $\"%1$\""
      DeleteRegKey SHCTX "Software\Classes\\{{protocol}}"
    ${EndIf}
  {{/each}}


  ; Delete uninstaller
  Delete "$INSTDIR\uninstall.exe"

  {{#each resources_ancestors}}
  RMDir /REBOOTOK "$INSTDIR\\{{this}}"
  {{/each}}
  RMDir "$INSTDIR"

  ; Remove shortcuts if not updating
  ${If} $UpdateMode <> 1
    !insertmacro DeleteAppUserModelId

    ; Remove start menu shortcut
    !insertmacro MUI_STARTMENU_GETFOLDER Application $AppStartMenuFolder
    !insertmacro IsShortcutTarget "$SMPROGRAMS\$AppStartMenuFolder\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    Pop $0
    ${If} $0 = 1
      !insertmacro UnpinShortcut "$SMPROGRAMS\$AppStartMenuFolder\${PRODUCTNAME}.lnk"
      Delete "$SMPROGRAMS\$AppStartMenuFolder\${PRODUCTNAME}.lnk"
      RMDir "$SMPROGRAMS\$AppStartMenuFolder"
    ${EndIf}
    !insertmacro IsShortcutTarget "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    Pop $0
    ${If} $0 = 1
      !insertmacro UnpinShortcut "$SMPROGRAMS\${PRODUCTNAME}.lnk"
      Delete "$SMPROGRAMS\${PRODUCTNAME}.lnk"
    ${EndIf}

    ; Remove desktop shortcuts
    !insertmacro IsShortcutTarget "$DESKTOP\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    Pop $0
    ${If} $0 = 1
      !insertmacro UnpinShortcut "$DESKTOP\${PRODUCTNAME}.lnk"
      Delete "$DESKTOP\${PRODUCTNAME}.lnk"
    ${EndIf}
  ${EndIf}

  ; Remove registry information for add/remove programs
  !if "${INSTALLMODE}" == "both"
    DeleteRegKey SHCTX "${UNINSTKEY}"
  !else if "${INSTALLMODE}" == "perMachine"
    DeleteRegKey HKLM "${UNINSTKEY}"
  !else
    DeleteRegKey HKCU "${UNINSTKEY}"
  !endif

  ; Removes the Autostart entry for ${PRODUCTNAME} from the HKCU Run key if it exists.
  ; This ensures the program does not launch automatically after uninstallation if it exists.
  ; If it doesn't exist, it does nothing.
  ; We do this when not updating (to preserve the registry value on updates)
  ${If} $UpdateMode <> 1
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${PRODUCTNAME}"
  ${EndIf}

  ; Delete app data if the checkbox is selected
  ; and if not updating
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    ; Clear the install location $INSTDIR from registry
    DeleteRegKey SHCTX "${MANUPRODUCTKEY}"
    DeleteRegKey /ifempty SHCTX "${MANUKEY}"

    ; Clear the install language from registry
    DeleteRegValue HKCU "${MANUPRODUCTKEY}" "Installer Language"
    DeleteRegKey /ifempty HKCU "${MANUPRODUCTKEY}"
    DeleteRegKey /ifempty HKCU "${MANUKEY}"

    SetShellVarContext current
    RmDir /r "$APPDATA\${BUNDLEID}"
    RmDir /r "$LOCALAPPDATA\${BUNDLEID}"
  ${EndIf}

  !ifmacrodef NSIS_HOOK_POSTUNINSTALL
    !insertmacro NSIS_HOOK_POSTUNINSTALL
  !endif

  ; Auto close if passive mode or updating
  ${If} $PassiveMode = 1
  ${OrIf} $UpdateMode = 1
    SetAutoClose true
  ${EndIf}
SectionEnd

Function RestorePreviousInstallLocation
  ReadRegStr $4 SHCTX "${MANUPRODUCTKEY}" ""
  StrCmp $4 "" +2 0
    StrCpy $INSTDIR $4
FunctionEnd

Function Skip
  Abort
FunctionEnd

Function SkipIfPassive
  ${IfThen} $PassiveMode = 1  ${|} Abort ${|}
FunctionEnd
Function un.SkipIfPassive
  ${IfThen} $PassiveMode = 1  ${|} Abort ${|}
FunctionEnd

Function CreateOrUpdateStartMenuShortcut
  ; We used to use product name as MAINBINARYNAME
  ; migrate old shortcuts to target the new MAINBINARYNAME
  StrCpy $R0 0

  !insertmacro IsShortcutTarget "$SMPROGRAMS\$AppStartMenuFolder\${PRODUCTNAME}.lnk" "$INSTDIR\$OldMainBinaryName"
  Pop $0
  ${If} $0 = 1
    !insertmacro SetShortcutTarget "$SMPROGRAMS\$AppStartMenuFolder\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    StrCpy $R0 1
  ${EndIf}

  !insertmacro IsShortcutTarget "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$INSTDIR\$OldMainBinaryName"
  Pop $0
  ${If} $0 = 1
    !insertmacro SetShortcutTarget "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    StrCpy $R0 1
  ${EndIf}

  ${If} $R0 = 1
    Return
  ${EndIf}

  ; Skip creating shortcut if in update mode or no shortcut mode
  ; but always create if migrating from wix
  ${If} $WixMode = 0
    ${If} $UpdateMode = 1
    ${OrIf} $NoShortcutMode = 1
      Return
    ${EndIf}
  ${EndIf}

  !if "${STARTMENUFOLDER}" != ""
    CreateDirectory "$SMPROGRAMS\$AppStartMenuFolder"
    CreateShortcut "$SMPROGRAMS\$AppStartMenuFolder\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    !insertmacro SetLnkAppUserModelId "$SMPROGRAMS\$AppStartMenuFolder\${PRODUCTNAME}.lnk"
  !else
    CreateShortcut "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    !insertmacro SetLnkAppUserModelId "$SMPROGRAMS\${PRODUCTNAME}.lnk"
  !endif
FunctionEnd

Function CreateOrUpdateDesktopShortcut
  ; We used to use product name as MAINBINARYNAME
  ; migrate old shortcuts to target the new MAINBINARYNAME
  !insertmacro IsShortcutTarget "$DESKTOP\${PRODUCTNAME}.lnk" "$INSTDIR\$OldMainBinaryName"
  Pop $0
  ${If} $0 = 1
    !insertmacro SetShortcutTarget "$DESKTOP\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    Return
  ${EndIf}

  ; Skip creating shortcut if in update mode or no shortcut mode
  ; but always create if migrating from wix
  ${If} $WixMode = 0
    ${If} $UpdateMode = 1
    ${OrIf} $NoShortcutMode = 1
      Return
    ${EndIf}
  ${EndIf}

  CreateShortcut "$DESKTOP\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
  !insertmacro SetLnkAppUserModelId "$DESKTOP\${PRODUCTNAME}.lnk"
FunctionEnd
