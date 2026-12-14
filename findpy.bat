@echo off
rem Sets PY to the full path of a working Python 3.9+ (skips the Microsoft Store placeholder).
set "PY="
for /f "delims=" %%E in ('py -3 -c "import sys;print(sys.executable)" 2^>nul') do set "PY=%%E"
if defined PY goto :eof
for %%P in (
  "%LOCALAPPDATA%\Programs\Python\Python313\python.exe"
  "%LOCALAPPDATA%\Programs\Python\Python312\python.exe"
  "%LOCALAPPDATA%\Programs\Python\Python311\python.exe"
  "%LOCALAPPDATA%\Programs\Python\Python310\python.exe"
  "C:\Program Files\Python313\python.exe"
  "C:\Program Files\Python312\python.exe"
  "C:\Program Files\Python311\python.exe"
) do if not defined PY if exist %%P set "PY=%%~P"
if defined PY goto :eof
for /f "delims=" %%E in ('python -c "import sys;assert sys.version_info>=(3,9);print(sys.executable)" 2^>nul') do set "PY=%%E"
