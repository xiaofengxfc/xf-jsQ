param(
  [Parameter(Mandatory=$true)][string]$Url,
  [Parameter(Mandatory=$true)][string]$Out,
  [int]$Width = 390,
  [int]$Height = 900
)
$edge = @(
  "C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
  "C:\Program Files\Microsoft\Edge\Application\msedge.exe"
) | Where-Object { Test-Path $_ } | Select-Object -First 1
$profile = Join-Path $env:TEMP ("edge-shot-" + [guid]::NewGuid().ToString("N").Substring(0,8))
if (Test-Path $Out) { Remove-Item $Out -Force }
& $edge --headless=new --disable-gpu --hide-scrollbars --window-size=$Width,$Height --virtual-time-budget=5000 --user-data-dir=$profile --screenshot=$Out $Url 2>&1 | Out-Null
Remove-Item -Recurse -Force $profile -ErrorAction SilentlyContinue
if (Test-Path $Out) { Write-Output ("saved " + $Out) } else { Write-Output "FAILED" }
