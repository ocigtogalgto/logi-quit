@echo off
setlocal
cd /d "%~dp0"
if not exist ".venv\Scripts\python.exe" (
  echo first run, setting up python...
  call findpy.bat
)
if not exist ".venv\Scripts\python.exe" (
  if not defined PY (
    echo Python 3 not found, run Setup.bat first.
    pause
    exit /b 1
  )
  %PY% -m venv .venv
)
".venv\Scripts\python.exe" -c "import hid" >nul 2>nul || ".venv\Scripts\python.exe" -m pip install -r requirements.txt
if errorlevel 1 (
  echo Could not install what the test needs. Check your internet connection and run this again.
  pause
  exit /b 1
)
".venv\Scripts\python.exe" -m logiquit.lodtest
pause
