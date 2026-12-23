@echo off
setlocal DisableDelayedExpansion
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0Install-MMBot-Arena.ps1" %*
set "result=%errorlevel%"
rem Started by a double-click: keep the window open so the messages can be read.
if "%~1"=="" echo %cmdcmdline% | findstr /i /c:"%~nx0" >nul && pause
exit /b %result%
