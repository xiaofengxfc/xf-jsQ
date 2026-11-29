$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$listener = Get-NetTCPConnection -LocalPort 8787 -State Listen -ErrorAction SilentlyContinue | Select-Object -First 1
if ($listener) {
  $process = Get-CimInstance Win32_Process -Filter "ProcessId=$($listener.OwningProcess)" -ErrorAction SilentlyContinue
  $commandLine = if ($process) { [string]$process.CommandLine } else { "" }
  if ($commandLine -match "src[\\/]index\.js") {
    Write-Host "Closing old accelerator process $($listener.OwningProcess) ..."
    & taskkill.exe /PID $listener.OwningProcess /T /F | Out-Null
    Start-Sleep -Seconds 1
  } else {
    $name = if ($process) { $process.Name } else { "unknown" }
    Write-Host "Port 8787 is occupied by $name. Close that program first."
    Read-Host "Press Enter to exit"
    exit 1
  }
}

$node = (Get-Command node).Source
Start-Process -FilePath $node -ArgumentList @("src/index.js") -WorkingDirectory $root
