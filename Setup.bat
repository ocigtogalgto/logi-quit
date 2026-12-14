@echo off
setlocal
cd /d "%~dp0"
echo Open Logi setup
echo.
call findpy.bat
if not defined PY (
  echo Python 3 is not installed.
  echo.
  choice /m "Install Python 3.12 from python.org now (via winget, for this user only)"
  if errorlevel 2 (
    echo Install it from https://www.python.org/downloads/ and run Setup.bat again.
    pause
    exit /b 1
  )
  winget install -e --id Python.Python.3.12 --scope user --accept-package-agreements --accept-source-agreements
  call findpy.bat
)
if not defined PY (
  echo Python still not found. Close this window, then run Setup.bat again.
  pause
  exit /b 1
)
if not exist ".venv\Scripts\python.exe" (
  echo Creating virtual environment...
  "%PY%" -m venv .venv || (echo Could not create .venv & pause & exit /b 1)
)
".venv\Scripts\python.exe" -m pip install --upgrade pip >nul
".venv\Scripts\python.exe" -m pip install -r requirements.txt || (echo pip install failed & pause & exit /b 1)
echo.
echo Done. Start Open Logi with OpenLogi.bat
pause
