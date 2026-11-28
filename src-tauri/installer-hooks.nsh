; Tras una actualización, el propio instalador reabre la app (el reinicio /R de NSIS falla en algunas cuentas).
!macro NSIS_HOOK_POSTINSTALL
  ${If} $UpdateMode = 1
    Exec '"$INSTDIR\mister-commissions.exe"'
  ${EndIf}
!macroend
