@echo off
setlocal
where pwsh >nul 2>nul
if errorlevel 1 goto missing
pwsh -NoProfile -ExecutionPolicy Bypass -File "%~dp0start.ps1" %*
set "code=%errorlevel%"
if not "%code%"=="0" pause
exit /b %code%

:missing
echo PowerShell 7 ^(pwsh^) is required.
echo Install it with: winget install --id Microsoft.PowerShell -e
echo Or download: https://aka.ms/powershell
pause
exit /b 1
