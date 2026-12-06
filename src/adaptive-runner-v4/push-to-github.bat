@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0push-to-github.ps1"
if %errorlevel% neq 0 (
    echo.
    echo [ERROR] Push failed. Check the message above.
    pause
    exit /b %errorlevel%
)
echo.
pause
