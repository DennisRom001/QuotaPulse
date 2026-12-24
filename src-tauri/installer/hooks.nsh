; LumeQuota was called QuotaPulse up to v1.5.2. The product name decides the
; install folder and the "Installed apps" entry, so without this an update
; would leave the old copy installed next to the new one.
;
; After the new files are in place, run the old per-user uninstaller silently:
; it removes its program files, shortcuts, "Installed apps" entry and startup
; entry. It is never given /DELETEAPPDATA, so settings and history stay (they
; live under the unchanged com.quotapulse.desktop identifier), and so does
; %LOCALAPPDATA%\QuotaPulse with the LiteLLM key and logs. LumeQuota adds its
; own startup entry on first launch when that setting is on.
!macro NSIS_HOOK_POSTINSTALL
  Push $R0
  Push $R1
  ReadRegStr $R0 HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\QuotaPulse" "InstallLocation"
  ${If} $R0 != ""
    ; Stored with quotes around it.
    StrCpy $R1 $R0 1
    ${If} $R1 == '"'
      StrCpy $R0 $R0 -1 1
    ${EndIf}
    ; Never when both share a folder: it would remove the new executable.
    ${If} $R0 != $INSTDIR
    ${AndIf} ${FileExists} "$R0\uninstall.exe"
      ExecWait '"$R0\uninstall.exe" /S _?=$R0'
      ; With _?= the uninstaller runs in place and cannot delete itself.
      Delete "$R0\uninstall.exe"
    ${EndIf}
  ${EndIf}
  Pop $R1
  Pop $R0
!macroend
