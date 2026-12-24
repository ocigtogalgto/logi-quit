@echo off
cd /d "%~dp0rust"
set "RUSTFLAGS=-C target-feature=+crt-static"
echo building logi quit, the first build takes a few minutes...
"%USERPROFILE%\.cargo\bin\cargo.exe" build --release > "%~dp0build-log.txt" 2>&1
if errorlevel 1 (
  echo build failed, see build-log.txt
  pause
  exit /b 1
)
copy /y "target\release\logiquit.exe" "%~dp0LogiQuit.exe" >nul
if errorlevel 1 (
  echo built, but LogiQuit.exe could not be replaced. close logi quit and run this again.
  pause
  exit /b 1
)
echo done: LogiQuit.exe
echo ok >> "%~dp0build-log.txt"
pause
