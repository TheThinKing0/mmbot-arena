@echo off
setlocal DisableDelayedExpansion
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0Launch-Unified.ps1" %*
exit /b %errorlevel%
