$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$listener = Get-NetTCPConnection -LocalPort 8787 -State Listen -ErrorAction SilentlyContinue | Select-Object -First 1
if ($listener) {
  $process = Get-Process -Id $listener.OwningProcess -ErrorAction SilentlyContinue
  if ($process -and $process.ProcessName -match "^node") {
    Write-Host "关闭旧控制台进程 $($process.Id) ..."
    & taskkill.exe /PID $process.Id /T /F | Out-Null
    Start-Sleep -Seconds 1
  } else {
    Write-Host "端口 8787 被 $($process.ProcessName) 占用，请先关闭该程序。"
    Read-Host "按回车退出"
    exit 1
  }
}

$node = (Get-Command node).Source
Start-Process -FilePath $node -ArgumentList @("src/index.js") -WorkingDirectory $root
