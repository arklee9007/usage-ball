!include "FileFunc.nsh"

!macro NSIS_HOOK_POSTINSTALL
  SetShellVarContext all
  CreateShortCut "$DESKTOP\Usage Ball.lnk" "$INSTDIR\usage-ball.exe"
  SetShellVarContext current
  IfSilent usageball_silent
  MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "是否在当前 Windows 用户登录时启动用量悬浮球？" IDNO usageball_no
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "UsageBall" "$\"$INSTDIR\usage-ball.exe$\""
  Goto usageball_done
usageball_no:
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "UsageBall"
  Goto usageball_done
usageball_silent:
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/AUTOSTART" $1
  IfErrors usageball_done
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "UsageBall" "$\"$INSTDIR\usage-ball.exe$\""
usageball_done:
  SetShellVarContext all
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  SetShellVarContext all
  Delete "$DESKTOP\Usage Ball.lnk"
  SetShellVarContext current
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "UsageBall"
  SetShellVarContext all
!macroend
