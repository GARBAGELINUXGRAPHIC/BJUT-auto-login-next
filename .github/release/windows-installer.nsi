!include "FileFunc.nsh"
!include "LogicLib.nsh"
!include "x64.nsh"

Name "BJUT Network Autologin"
OutFile "release-assets/BJUT.Network.Autologin.Setup.${VERSION}.exe"
Icon "src-tauri/icons/icon.ico"
RequestExecutionLevel user
SilentInstall silent
SetCompress off

Section
  InitPluginsDir
  SetOutPath "$PLUGINSDIR"

  ${If} ${IsNativeARM64}
    File /oname=setup.exe "release-assets/windows-aarch64.exe"
  ${ElseIf} ${RunningX64}
    File /oname=setup.exe "release-assets/windows-x86_64.exe"
  ${Else}
    File /oname=setup.exe "release-assets/windows-i686.exe"
  ${EndIf}

  ${GetParameters} $0
  ClearErrors
  ExecWait '"$PLUGINSDIR\setup.exe" $0' $1
  ${If} ${Errors}
    MessageBox MB_OK|MB_ICONSTOP "Unable to start the BJUT Network Autologin installer." /SD IDOK
    SetErrorLevel 2
  ${Else}
    SetErrorLevel $1
  ${EndIf}
SectionEnd
