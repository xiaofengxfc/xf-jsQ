@echo off
setlocal
cd /d "%~dp0"

powershell -NoProfile -ExecutionPolicy Bypass -Command "$c=Get-NetTCPConnection -LocalPort 8787 -State Listen -ErrorAction SilentlyContinue | Select-Object -First 1; if($c){ $s=$null; try { $s=Invoke-RestMethod 'http://127.0.0.1:8787/api/status' -TimeoutSec 2 } catch {}; if($s -and $s.data.version -eq '0.3.0'){ Start-Process 'http://127.0.0.1:8787'; exit 10 }; if($s){ & taskkill.exe /PID $c.OwningProcess /T /F | Out-Null; exit 1 }; exit 11 }; exit 1"
if %errorlevel%==10 (
  echo 已有最新版控制台在运行，已为你打开浏览器。
  timeout /t 2 >nul
  exit /b 0
)
if %errorlevel%==11 (
  echo 端口 8787 被其他程序占用，请先关闭该程序。
  pause
  exit /b 0
)

if not exist node_modules (
  echo 首次运行，正在安装依赖...
  call npm install --no-audit --no-fund
)
node src/index.js
pause
