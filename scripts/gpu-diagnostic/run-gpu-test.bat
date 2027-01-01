@echo off
setlocal
cd /d "%~dp0"
set "OUT=GPU-report-%RANDOM%-%RANDOM%"
studio.exe --benchmark-gpu --output "%OUT%"
set "RESULT=%ERRORLEVEL%"
echo Report: %OUT%\report.json
echo Exit status: %RESULT%
pause
exit /b %RESULT%
