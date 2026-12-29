; Added to the installer Tauri makes.
;
; The uninstaller has a box, off by default, to delete the app's data too. By
; itself that is only the window's browser storage. This is the rest: chats,
; settings, coding runs and the llama.cpp the app downloaded. Models are kept
; elsewhere and stay. A folder set with LOWERBEAM_DATA_DIR stays as well.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    SetShellVarContext current
    ; Not RMDir /r: rmdir removes a link to a folder and leaves the folder alone.
    nsExec::Exec '"$SYSDIR\cmd.exe" /d /c rmdir /s /q "$LOCALAPPDATA\Lowerbeam\Data"'
    Pop $0
    RMDir "$LOCALAPPDATA\Lowerbeam"
  ${EndIf}
!macroend
