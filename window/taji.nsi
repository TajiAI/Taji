; Taji's Windows installer: packager's win32 package laid verbatim, per user and
; with no administrator, at %LOCALAPPDATA%\Programs\Taji (Taji.exe, Electron's
; DLLs, locales\, resources\{app.asar,bin,skills,digest,python,plugins,the notices,commit}), a Start menu
; entry and an uninstaller in Settings > Apps. `package.sh windows` compiles it
; with makensis 3, defining VERSION, PACKAGE (the package directory), ICON and
; OUTFILE, and for a signed build SIGN (a jsign command) and PLUGINS (the signed copies of NSIS's plugin DLLs). Commands per NSIS 3's
; reference (nsis.sourceforge.io/Docs, read 2026-09-29).

Unicode true
ManifestDPIAware true
RequestExecutionLevel user
; Per file, not /SOLID: makensis 3.13 dies (bus error) once a solid block passes 2 GiB.
SetCompressor lzma
; A held file offers Retry or Cancel, never Ignore: an old app.asar under a new
; Taji.exe fails the asar integrity check and the window will not start.
AllowSkipFiles off

!include FileFunc.nsh
!include LogicLib.nsh
!include MUI2.nsh

!define UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\Taji"

Name "Taji"
; The installer's version resource; makensis -WX wants every standard key.
VIProductVersion "${VERSION}.0"
VIAddVersionKey ProductName "Taji"
VIAddVersionKey ProductVersion "${VERSION}"
VIAddVersionKey FileVersion "${VERSION}"
VIAddVersionKey FileDescription "Taji Setup"
VIAddVersionKey LegalCopyright "Taji"
; The uninstaller stub exists only inside this build; package.sh signs the installer itself.
!ifdef SIGN
  !uninstfinalize '${SIGN} "%1"'
!endif
; NSIS's stock plugin DLLs are unsigned and Smart App Control checks every module the installer loads, so a signed build loads these signed copies first.
!ifdef PLUGINS
  !addplugindir /x86-unicode "${PLUGINS}"
!endif
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\Taji"

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_UNCONFIRMPAGE_TEXT_TOP "This removes Taji's program files and its entry from your agent apps. Sign out of Tailscale, unlink channels and revoke brokerage grants in Taji first: nothing runs after this. Your vault, desks and settings (%LOCALAPPDATA%\Taji) and Taji's own files (%USERPROFILE%\.taji) stay: delete those two folders to remove them too."
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

; Taji's own directory is the one holding Taji.exe; the uninstaller removes
; only a directory the installer marked, so a foreign one is never emptied.
!define MARKER ".taji-install"

; The README's floor, Windows 11 24H2 build 26100.9278: CurrentBuildNumber and UBR (the update revision) are
; in the registry's Windows NT\CurrentVersion, read through its 64-bit view (this installer is 32-bit). 25H2 is build 26200.
Function .onInit
  SetRegView 64
  ReadRegStr $0 HKLM "SOFTWARE\Microsoft\Windows NT\CurrentVersion" CurrentBuildNumber
  ReadRegDWORD $1 HKLM "SOFTWARE\Microsoft\Windows NT\CurrentVersion" UBR
  SetRegView default
  StrCpy $2 ok
  ${If} $0 < 26100
    StrCpy $2 old
  ${ElseIf} $0 = 26100
  ${AndIf} $1 < 9278
    StrCpy $2 old
  ${EndIf}
  ${If} $2 == old
    MessageBox MB_OK|MB_ICONSTOP "Taji needs Windows 11 24H2 or later with its latest updates (build 26100.9278). Run Windows Update, then run this installer again." /SD IDOK
    Abort
  ${EndIf}
  ; /D= is the only way to choose the target, and the install deletes the
  ; target's top-level files: a non-empty directory with neither Taji.exe nor the
  ; marker is not Taji's (StopTaji deletes Taji.exe; the marker outlives every abort).
  ${IfNot} ${FileExists} "$INSTDIR\Taji.exe"
  ${AndIfNot} ${FileExists} "$INSTDIR\${MARKER}"
  ${AndIf} ${FileExists} "$INSTDIR\*.*"
    StrCpy $2 ""
    FindFirst $0 $1 "$INSTDIR\*.*"
    ${DoWhile} $1 != ""
      ${If} $1 != "."
      ${AndIf} $1 != ".."
        StrCpy $2 foreign
        ${Break}
      ${EndIf}
      FindNext $0 $1
    ${Loop}
    FindClose $0
    ${If} $2 == foreign
      MessageBox MB_OK|MB_ICONSTOP "$INSTDIR already holds files and is not a Taji install. Choose an empty folder with /D=, then run this installer again." /SD IDOK
      Abort
    ${EndIf}
  ${EndIf}
FunctionEnd

; Over a running Taji, its kernel stops first: `taji quit` posts ui/quit and
; waits for it, and exits 0 when nothing runs. Never `--yes`: while the kernel
; holds exits it refuses, exiting 3 (2 up to 0.5.0), and the install aborts with its words, so
; nothing stops a person's exits unasked (under /S too, the words in the log).
; The window leaves on its own once the port closes (its probe runs each
; second); deleting Taji.exe, which succeeds only once no process maps it, is
; the proof it has, waited for up to 15 s. No forced kill. Between the quit
; and the copy, a live agent session's bridge (bun.exe running taji-mcp.js)
; may boot a missing or half-written taji.exe: one failed tool call, accepted.
!macro StopTaji
  ${If} ${FileExists} "$INSTDIR\resources\bin\taji.exe"
    nsExec::ExecToStack '"$INSTDIR\resources\bin\taji.exe" quit'
    Pop $0
    Pop $1
    DetailPrint "$1"
    ${If} $0 == 3
    ${OrIf} $0 == 2
      MessageBox MB_OK|MB_ICONSTOP "$1$\r$\nQuit Taji from its window, then run this installer again." /SD IDOK
      Abort "$1"
    ${EndIf}
  ${EndIf}
  ${Do}
    StrCpy $R3 0
    ${Do}
      ClearErrors
      Delete "$INSTDIR\Taji.exe"
      ${IfNot} ${Errors}
        StrCpy $R3 gone
        ${Break}
      ${EndIf}
      Sleep 500
      IntOp $R3 $R3 + 1
    ${LoopUntil} $R3 >= 30
    ${If} $R3 == gone
      ${Break}
    ${EndIf}
    ${If} ${Cmd} `MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Taji is still running. Close it, then Retry." /SD IDCANCEL IDCANCEL`
      Abort
    ${EndIf}
  ${Loop}
!macroend

; A file a running process still holds after StopTaji (an agent session's
; `taji.exe mcp` and the bun.exe it runs, a `taji.exe ui` an agent started) cannot be deleted or
; overwritten; Windows lets a running image be renamed (unmeasured), so it is moved to $INSTDIR\old\<name>.<n>, out of every directory these
; loops walk, and the new one written in its place. The kernel empties old\ at
; its next boot (taji::resources::sweep_set_aside). A file that will not move
; either offers Retry or Cancel.
!macro SetAsideDir DIR
  ${If} ${FileExists} "${DIR}\*.*"
    FindFirst $R0 $R1 "${DIR}\*.*"
    ${DoWhile} $R1 != ""
      ${If} $R1 != "."
      ${AndIf} $R1 != ".."
      ${AndIf} $R1 != "${MARKER}"
      ${AndIfNot} ${FileExists} "${DIR}\$R1\*.*"
        ${Do}
          ClearErrors
          Delete "${DIR}\$R1"
          ${IfNot} ${Errors}
            ${Break}
          ${EndIf}
          CreateDirectory "$INSTDIR\old"
          StrCpy $R2 1
          ${While} ${FileExists} "$INSTDIR\old\$R1.$R2"
            IntOp $R2 $R2 + 1
          ${EndWhile}
          ClearErrors
          Rename "${DIR}\$R1" "$INSTDIR\old\$R1.$R2"
          ${IfNot} ${Errors}
            DetailPrint "$R1 is in use: set aside as old\$R1.$R2"
            ${Break}
          ${EndIf}
          ${If} ${Cmd} `MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$R1 is in use and cannot be replaced. Close Taji and your agent sessions, then Retry." /SD IDCANCEL IDCANCEL`
            Abort
          ${EndIf}
        ${Loop}
      ${EndIf}
      FindNext $R0 $R1
    ${Loop}
    FindClose $R0
  ${EndIf}
!macroend

Section
  ; Written before anything is deleted, so a rerun after any abort finds it.
  CreateDirectory "$INSTDIR"
  FileOpen $0 "$INSTDIR\${MARKER}" w
  FileClose $0
  !insertmacro StopTaji
  !insertmacro SetAsideDir "$INSTDIR"
  !insertmacro SetAsideDir "$INSTDIR\locales"
  !insertmacro SetAsideDir "$INSTDIR\resources"
  !insertmacro SetAsideDir "$INSTDIR\resources\bin"
  ; Sources no process holds; the kernel lays them into %USERPROFILE%\.taji at
  ; its next boot.
  RMDir /r "$INSTDIR\resources\skills"
  ; The kernel loads every directory here: a plugin a later version drops must not linger.
  RMDir /r "$INSTDIR\resources\plugins"
  ; The shortcut's working directory is $OUTDIR.
  SetOutPath "$INSTDIR"
  File /r "${PACKAGE}\*"

  CreateShortcut "$SMPROGRAMS\Taji.lnk" "$INSTDIR\Taji.exe"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayName" "Taji"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL}" "Publisher" "Taji"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayIcon" "$INSTDIR\Taji.exe"
  WriteRegStr HKCU "${UNINSTALL}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL}" "InstallLocation" "$INSTDIR"
  WriteRegDWORD HKCU "${UNINSTALL}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${UNINSTALL}" "EstimatedSize" $0

  ; The window, which boots its own kernel (resources\bin\taji.exe).
  Exec '"$INSTDIR\Taji.exe"'
SectionEnd

Section "Uninstall"
  !insertmacro StopTaji
  nsExec::ExecToLog '"$INSTDIR\resources\bin\taji.exe" register remove'
  Pop $0
  Delete "$SMPROGRAMS\Taji.lnk"
  DeleteRegKey HKCU "${UNINSTALL}"
  ; "Open Taji at login" (window/src/login.ts): Electron names both values for the app's id.
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "is.taji.app"
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run" "is.taji.app"
  ; The uninstaller runs from a copy in the temp dir, so it can remove its own.
  ${If} ${FileExists} "$INSTDIR\${MARKER}"
    RMDir /r "$INSTDIR"
    ${If} ${FileExists} "$INSTDIR\*.*"
      ; RMDir took the marker with the rest: the leftovers stay Taji's for a reinstall.
      FileOpen $0 "$INSTDIR\${MARKER}" w
      FileClose $0
      DetailPrint "Still in use, so kept: $INSTDIR. Delete it once your agent sessions are closed."
    ${EndIf}
  ${Else}
    DetailPrint "Kept: $INSTDIR, which this installer did not mark as Taji's. Delete it yourself if it is Taji's."
  ${EndIf}
  DetailPrint "Kept: your vault, desks and settings in %LOCALAPPDATA%\Taji, and Taji's own files in %USERPROFILE%\.taji."
SectionEnd
