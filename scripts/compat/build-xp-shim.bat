@echo off
setlocal
rem Build Windows XP compatibility shim (bx.dll, x86) with MSVC, no CRT, no stack protector.
rem Keep this file ASCII-only: cmd.exe decodes it with the system ANSI codepage.
set "SCRIPT_DIR=%~dp0"
set "OUT=%~1"
if "%OUT%"=="" set "OUT=%SCRIPT_DIR%bx_x86.dll"
set "VCVARS=C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Auxiliary\Build\vcvars32.bat"
if not exist "%VCVARS%" (
  echo [xp-shim] vcvars32.bat not found: %VCVARS% 1^>^&2
  exit /b 1
)
call "%VCVARS%" >nul
if errorlevel 1 exit /b 1
pushd "%SCRIPT_DIR%"
cl /nologo /LD /O1 /GS- /source-charset:utf-8 /D_WIN32_WINNT=0x0501 hiwara_compat_xp.c /link /DEF:bx_x86.def /NODEFAULTLIB /ENTRY:DllMain kernel32.lib ntdll.lib shell32.lib ole32.lib advapi32.lib ws2_32.lib /OUT:"%OUT%"
set "RC=%ERRORLEVEL%"
popd
exit /b %RC%
