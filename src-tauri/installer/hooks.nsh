!include "FileFunc.nsh"

Var UsageBallExisting

!macro NSIS_HOOK_PREINSTALL
  StrCpy $UsageBallExisting 0
  IfFileExists "$INSTDIR\usage-ball.exe" 0 +2
  StrCpy $UsageBallExisting 1
!macroend

!macro NSIS_HOOK_POSTINSTALL
  SetShellVarContext all
  SetOutPath "$INSTDIR"
  CreateShortCut "$DESKTOP\Usage Ball.lnk" "$INSTDIR\usage-ball.exe" "" "$INSTDIR\app-icon.ico" 0
  System::Call 'Shell32::SHChangeNotify(i 0x08000000, i 0, i 0, i 0)'
  SetShellVarContext current
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/AUTOSTART" $1
  IfErrors 0 usageball_yes
  StrCmp $UsageBallExisting 1 usageball_done
  StrCmp $UpdateMode 1 usageball_done
  IfSilent usageball_yes
  MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON1 "是否在当前 Windows 用户登录时启动用量悬浮球？" IDNO usageball_no
usageball_yes:
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "UsageBall" "$\"$INSTDIR\usage-ball.exe$\""
  Goto usageball_done
usageball_no:
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "UsageBall"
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
