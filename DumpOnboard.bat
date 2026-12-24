@echo off
cd /d "%~dp0"
if not exist ".venv\Scripts\python.exe" (
  echo Run Setup.bat first.
  pause
  exit /b 1
)
".venv\Scripts\python.exe" -m logiquit.dump > dump-err.txt 2>&1
if errorlevel 1 (echo it failed, see dump-err.txt) else echo done: onboard-dump.txt
pause
