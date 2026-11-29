@echo off
setlocal
cd /d "%~dp0"
powershell -NoProfile -ExecutionPolicy Bypass -Command "Start-Process powershell -Verb RunAs -ArgumentList @('-NoProfile','-ExecutionPolicy','Bypass','-File','%~dp0scripts\launch-admin.ps1')"
if errorlevel 1 (
  echo Failed to request administrator privileges.
  pause
)
