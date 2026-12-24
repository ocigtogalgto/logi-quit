@echo off
setlocal
if not exist "%~dp0.venv\Scripts\python.exe" (
  echo Run Setup.bat first.
  exit /b 1
)
set "PYTHONPATH=%~dp0"
"%~dp0.venv\Scripts\python.exe" -m logiquit %*
