; Tauri's stock NSIS template includes this file through installerHooks.
; The installer is per-user, so Echo updates HKCU\Environment\Path.

${Using:StrFunc} StrStr
${Using:StrFunc} UnStrRep

!macro NSIS_HOOK_POSTINSTALL
  Call EchoAddInstallDirectoryToUserPath
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  Call un.EchoRemoveInstallDirectoryFromUserPath
!macroend

Function EchoAddInstallDirectoryToUserPath
  ReadRegStr $0 HKCU "Environment" "Path"
  StrCpy $1 ";$0;"
  ${StrStr} $2 "$1" ";$INSTDIR;"
  StrCmp $2 "" echo_path_add
  Goto echo_path_add_done

  echo_path_add:
    StrCmp $0 "" echo_path_write_only
    WriteRegExpandStr HKCU "Environment" "Path" "$0;$INSTDIR"
    Goto echo_path_add_done

  echo_path_write_only:
    WriteRegExpandStr HKCU "Environment" "Path" "$INSTDIR"

  echo_path_add_done:
    Call EchoBroadcastEnvironmentChange
FunctionEnd

Function un.EchoRemoveInstallDirectoryFromUserPath
  ReadRegStr $0 HKCU "Environment" "Path"
  StrCmp $0 "" echo_path_remove_done

  ; Padding makes the replacement match a complete semicolon-delimited entry.
  StrCpy $1 ";$0;"
  ${UnStrRep} $1 "$1" ";$INSTDIR;" ";"
  ; Remove the padding that was added above.
  StrCpy $1 $1 -1 1
  StrCmp $1 "" echo_path_delete_value
  WriteRegExpandStr HKCU "Environment" "Path" "$1"
  Goto echo_path_remove_done

  echo_path_delete_value:
    DeleteRegValue HKCU "Environment" "Path"

  echo_path_remove_done:
    Call un.EchoBroadcastEnvironmentChange
FunctionEnd

Function EchoBroadcastEnvironmentChange
  ; HWND_BROADCAST, WM_SETTINGCHANGE, lParam = "Environment".
  System::Call 'user32::SendMessageTimeout(p 0xffff, i 0x001A, p 0, t "Environment", i 0x0002, i 5000, *p .r0)'
FunctionEnd

Function un.EchoBroadcastEnvironmentChange
  System::Call 'user32::SendMessageTimeout(p 0xffff, i 0x001A, p 0, t "Environment", i 0x0002, i 5000, *p .r0)'
FunctionEnd
