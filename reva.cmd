@echo off
rem Usa el reva.exe nativo de Windows si ya está compilado (scripts\build-windows.cmd);
rem si no, el binario de WSL.
if exist "%~dp0target\release\reva.exe" (
  "%~dp0target\release\reva.exe" %*
) else (
  wsl -d Ubuntu-22.04 -- bash -lc "/home/kabraxking/reva/target/release/reva %*"
)
