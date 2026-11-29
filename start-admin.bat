@echo off
setlocal
cd /d "%~dp0"
powershell -NoProfile -ExecutionPolicy Bypass -Command "$node=(Get-Command node).Source; Start-Process -FilePath $node -ArgumentList @('src/index.js') -WorkingDirectory '%~dp0' -Verb RunAs"
