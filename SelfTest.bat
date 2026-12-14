@echo off
cd /d "%~dp0"
echo Open Logi self-test > selftest-log.txt
call findpy.bat
if not defined PY (
  echo FAIL  no working Python 3 found - run Setup.bat >> selftest-log.txt
  exit /b 1
)
echo Python: %PY% >> selftest-log.txt
if not exist ".venv\Scripts\python.exe" (
  "%PY%" -m venv .venv
) >> selftest-log.txt 2>&1
".venv\Scripts\python.exe" -m pip install -q -r requirements.txt > pip-log.txt 2>&1
".venv\Scripts\python.exe" -m openlogi.selftest
