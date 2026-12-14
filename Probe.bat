@echo off
cd /d "%~dp0"
".venv\Scripts\python.exe" -m openlogi.probe > probe-err.txt 2>&1
