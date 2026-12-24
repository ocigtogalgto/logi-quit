@echo off
rem Sets PY to a command that starts Python 3.9+ (skips the Microsoft Store placeholder).
rem Use it as %PY% without quotes. Paths are never read back from Python's output, because
rem letters like those in "Juergen" written with an umlaut get mangled on the way.
set PY=
py -3 -c "import sys;sys.exit(sys.version_info<(3,9))" >nul 2>nul && set PY=py -3
if defined PY goto :eof
for %%P in (
  "%LOCALAPPDATA%\Programs\Python\Python314\python.exe"
  "%LOCALAPPDATA%\Programs\Python\Python313\python.exe"
  "%LOCALAPPDATA%\Programs\Python\Python312\python.exe"
  "%LOCALAPPDATA%\Programs\Python\Python311\python.exe"
  "%LOCALAPPDATA%\Programs\Python\Python310\python.exe"
  "C:\Program Files\Python314\python.exe"
  "C:\Program Files\Python313\python.exe"
  "C:\Program Files\Python312\python.exe"
  "C:\Program Files\Python311\python.exe"
) do if not defined PY if exist %%P set PY=%%P
if defined PY goto :eof
python -c "import sys;sys.exit(sys.version_info<(3,9))" >nul 2>nul && set PY=python
