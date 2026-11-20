@echo off
rem Doble clic: instala lo que falte (winget) y compila Reva con sus instaladores.
cd /d "%~dp0.."
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0build-windows.ps1" -Install %*
pause
