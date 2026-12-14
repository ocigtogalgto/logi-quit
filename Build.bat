@echo off
cd /d "%~dp0rust"
set "RUSTFLAGS=-C target-feature=+crt-static"
echo building open logi, the first build takes a few minutes...
"%USERPROFILE%\.cargo\bin\cargo.exe" build --release > "%~dp0build-log.txt" 2>&1
if errorlevel 1 (
  echo build failed, see build-log.txt
  pause
  exit /b 1
)
copy /y "target\release\openlogi.exe" "%~dp0OpenLogi.exe" >nul
echo done: OpenLogi.exe
echo ok >> "%~dp0build-log.txt"
pause
