@echo off
cd /d "%~dp0"
".venv\Scripts\python.exe" -m openlogi.dump > dump-err.txt 2>&1
