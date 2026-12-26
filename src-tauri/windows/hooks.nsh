; 安装包钩子（tauri.conf.json → bundle.windows.nsis.installerHooks）。
; 安装、卸载界面在 installer.nsi，这里只管装、卸时要多做的事。

; ───── 手机互传的防火墙规则（src-tauri/src/phone.rs）─────
; 手机连电脑的端口要让 Windows 防火墙放行，不然第一次开启时会弹出系统的「允许访问」提示。
; 只在按所有用户安装（管理员）时加：入站、TCP、只对「专用网络」，程序限定为安装目录里的 exe；
; 先删同名旧规则再加（覆盖安装、换了安装位置都只留一条）；卸载时删。按当前用户安装的没有管理员权限，加不了，留给系统的提示
!define PLUCKR_FW_RULE "Pluckr 手机互传"

!macro PluckrFirewallRemove
  nsExec::Exec 'netsh advfirewall firewall delete rule name="${PLUCKR_FW_RULE}"'
  Pop $0
!macroend

!macro PluckrFirewallRule
  nsExec::Exec 'netsh advfirewall firewall add rule name="${PLUCKR_FW_RULE}" dir=in action=allow program="$INSTDIR\${MAINBINARYNAME}.exe" protocol=TCP profile=private'
  Pop $0
!macroend

; 本项目的 tauri.conf.json 是 perMachine（一律所有用户、管理员）；改成 both 时按用户在安装页选的，currentUser 不加
!macro PluckrFirewallAdd
  !insertmacro PluckrFirewallRemove
  !if "${INSTALLMODE}" == "perMachine"
    !insertmacro PluckrFirewallRule
  !else if "${INSTALLMODE}" == "both"
    ${If} $MultiUser.InstallMode == "AllUsers"
      !insertmacro PluckrFirewallRule
    ${EndIf}
  !endif
!macroend

; ───── 文件搜索的后台 Everything（src-tauri/src/everything.rs）─────
; 普通权限的 Everything 实例靠「Everything」服务读 NTFS 文件总表：选择组件页勾了「文件搜索」，安装程序（本来就是管理员身份）顺手装上，不多弹 UAC；
; 没勾的话 everything.exe 照样带上（不运行不占内存），以后在插件里点「安装」再装服务。
; 「是不是我们的服务」只看服务登记的程序是不是安装目录里的 everything.exe（Everything 登记的格式是 "路径" -svc）：
; 用户自己装的 Everything 的服务不重装、不停、不删（不然卸载本软件会把用户的 Everything 弄坏）。
!define PLUCKR_EV_EXE "$INSTDIR\everything\everything.exe"
!define PLUCKR_EV_SERVICE_KEY "SYSTEM\CurrentControlSet\Services\Everything"
; 我们的实例（-instance Pluckr）的消息窗口类名
!define PLUCKR_EV_WINDOW "EVERYTHING_TASKBAR_NOTIFICATION_(Pluckr)"
; 安装时勾没勾文件搜索：写在这里，软件第一次运行时读（everything.rs 的 chosen_at_install），卸载时删。
; 安装程序是 32 位的，一律用 HKLM64 读写（软件是 64 位的）；不用 SetRegView 切换：模板的 SetContext 已经切到 64 位，
; 切回 default 会让后面找旧安装目录、写卸载信息的读写跑到 32 位那边
!define PLUCKR_KEY "Software\Pluckr"

; 记下勾没勾文件搜索：1 / 0
!macro PluckrSaveChoice value
  WriteRegDWORD HKLM64 "${PLUCKR_KEY}" "FileSearch" ${value}
!macroend

; 覆盖安装时选择组件页的默认：上次没勾文件搜索的，这次也不勾（installer.nsi 的 PluckrRestoreComponents 调）
!macro PluckrLastChoice out
  ClearErrors
  ReadRegDWORD ${out} HKLM64 "${PLUCKR_KEY}" "FileSearch"
  ${If} ${Errors}
    StrCpy ${out} 1
  ${EndIf}
!macroend

; 服务只从 Program Files 里装：服务以 SYSTEM 身份运行它登记的程序，安装到普通用户能改的地方（自选的目录）就等于把最高权限交出去。
; 和插件里「安装」的规则一样（everything.rs 的 service_path_allowed）。out = 1 可以装
!macro PluckrServiceAllowed out
  StrCpy ${out} 0
  StrLen $3 "$PROGRAMFILES64\"
  StrCpy $4 "$INSTDIR\" $3
  ${If} $4 == "$PROGRAMFILES64\"
    StrCpy ${out} 1
  ${EndIf}
!macroend

; 让我们的实例退出（它会先存好索引），最多等 5 秒；退不掉就中止（exe 被占着，覆盖、删除不了）。
; -exit 只对同一个登录会话里的实例有效，安装程序就在用户的会话里跑
!macro PluckrStopEverything
  ${If} ${FileExists} "${PLUCKR_EV_EXE}"
    FindWindow $0 "${PLUCKR_EV_WINDOW}"
    ${If} $0 <> 0
      nsExec::Exec '"${PLUCKR_EV_EXE}" -instance Pluckr -exit'
      Pop $0
      StrCpy $1 0
      ${Do}
        Sleep 200
        IntOp $1 $1 + 1
        FindWindow $0 "${PLUCKR_EV_WINDOW}"
        ${IfThen} $1 >= 25 ${|} ${ExitDo} ${|}
      ${LoopUntil} $0 = 0
      ${If} $0 <> 0
        MessageBox MB_ICONSTOP "$(pluckrStopFailed)" /SD IDOK
        Abort
      ${EndIf}
    ${EndIf}
  ${EndIf}
!macroend

; 停我们的服务（指向安装目录的那个）；停不掉就中止。net stop：0 = 停了，2 = 本来就没在运行
!macro PluckrStopOurService
  ReadRegStr $2 HKLM "${PLUCKR_EV_SERVICE_KEY}" "ImagePath"
  ${If} $2 == '"${PLUCKR_EV_EXE}" -svc'
    nsExec::Exec 'net stop Everything'
    Pop $0
    ${If} $0 <> 0
    ${AndIf} $0 <> 2
      MessageBox MB_ICONSTOP "$(pluckrStopFailed)" /SD IDOK
      Abort
    ${EndIf}
  ${EndIf}
!macroend

; 覆盖安装（更新）前：先确认关掉主程序（用户点取消就整个中止，什么都还没动；模板后面再查一次时它已经不在跑了），
; 再关我们的实例、停我们的服务，exe 才换得掉
!macro NSIS_HOOK_PREINSTALL
  !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
  !insertmacro PluckrStopEverything
  !insertmacro PluckrStopOurService
!macroend

; 主程序装完：先记成「没选文件搜索」，选了的话后面的文件搜索组件再改成 1（installer.nsi 的 SecFileSearch）。
; 上一版装的服务（指向我们的）在安装前被停掉了，不管这次勾没勾都重新启动，恢复原样
!macro NSIS_HOOK_POSTINSTALL
  !insertmacro PluckrFirewallAdd
  !insertmacro PluckrSaveChoice 0
  ReadRegStr $2 HKLM "${PLUCKR_EV_SERVICE_KEY}" "ImagePath"
  ${If} $2 == '"${PLUCKR_EV_EXE}" -svc'
    nsExec::Exec 'net start Everything'
    Pop $0
  ${EndIf}
!macroend

; 「文件搜索」组件（选择组件页勾了才装）：没有 Everything 服务就装上（-install-service 装完自动启动）；
; 已经有了（上一版装的，或用户自己的）就只确保它在运行。不在 Program Files 里的安装不装服务，告诉用户一声
!macro PluckrFileSearchInstall
  !insertmacro PluckrSaveChoice 1
  ReadRegStr $2 HKLM "${PLUCKR_EV_SERVICE_KEY}" "ImagePath"
  ${If} $2 != ""
    nsExec::Exec 'net start Everything'
    Pop $0
  ${Else}
    !insertmacro PluckrServiceAllowed $5
    ${If} $5 = 1
      nsExec::Exec '"${PLUCKR_EV_EXE}" -install-service'
      Pop $0
    ${Else}
      MessageBox MB_ICONINFORMATION "$(pluckrNotProgramFiles)" /SD IDOK
    ${EndIf}
  ${EndIf}
!macroend

; 卸载时清掉开机自启：任务计划和注册表启动项，名字和 src/autostart.rs 里的一致。
; 覆盖安装（更新）时安装程序也会带 /UPDATE 跑一遍旧的卸载程序，那时不动，免得把用户的自启设置清掉。
; 同样只在真卸载时：先确认关掉主程序（点取消就中止），再关我们的 Everything 实例、删掉我们装的服务和安装时的选择
!macro NSIS_HOOK_PREUNINSTALL
  ${If} $UpdateMode <> 1
    !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
    !insertmacro PluckrStopEverything
    nsExec::Exec 'schtasks /delete /tn "Pluckr" /f'
    Pop $0
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Pluckr"
    ReadRegStr $2 HKLM "${PLUCKR_EV_SERVICE_KEY}" "ImagePath"
    ${If} $2 == '"${PLUCKR_EV_EXE}" -svc'
      nsExec::Exec '"${PLUCKR_EV_EXE}" -uninstall-service'
      Pop $0
    ${EndIf}
    DeleteRegKey HKLM64 "${PLUCKR_KEY}"
    ; 系统通知登记的软件名（toast.rs）
    DeleteRegKey HKCU "Software\Classes\AppUserModelId\${BUNDLEID}"
    !insertmacro PluckrFirewallRemove
  ${EndIf}
!macroend

; 卸载完再看一眼主程序删掉没有：刚装好就卸载时，杀毒软件可能正在扫描它、短时间占着，模板只删一次、删不掉也不说，
; 文件和安装文件夹就留下了。隔一会儿再删，最多等 5 秒，还不行就等重启时删。覆盖安装时带 /UPDATE 跑的不管
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
  ${AndIf} ${FileExists} "$INSTDIR\${MAINBINARYNAME}.exe"
    StrCpy $1 0
    ${Do}
      Sleep 250
      IntOp $1 $1 + 1
      Delete "$INSTDIR\${MAINBINARYNAME}.exe"
      ${IfThen} $1 >= 20 ${|} ${ExitDo} ${|}
    ${LoopWhile} ${FileExists} "$INSTDIR\${MAINBINARYNAME}.exe"
    Delete /REBOOTOK "$INSTDIR\${MAINBINARYNAME}.exe"
    RMDir /REBOOTOK "$INSTDIR"
  ${EndIf}
!macroend
