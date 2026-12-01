# 下载种子清单里写死 coverUrl 的封面（商店接口拿不到的条目）。
param([Parameter(Mandatory = $true)][string]$PlanPath)
$ProgressPreference = 'SilentlyContinue'
$ua = @{ 'User-Agent' = 'Mozilla/5.0 (Windows NT 10.0; Win64; x64)' }
$jobs = Get-Content $PlanPath -Raw | ConvertFrom-Json
$ok = 0
$fail = 0
foreach ($job in $jobs) {
  try {
    $parent = Split-Path -Parent $job.dst
    if ($parent) { New-Item -ItemType Directory -Force -Path $parent | Out-Null }
    Invoke-WebRequest -Uri $job.url -UseBasicParsing -TimeoutSec 30 -Headers $ua -OutFile $job.dst
    if ((Test-Path $job.dst) -and ((Get-Item $job.dst).Length -gt 1000)) { $ok++ } else { $fail++ }
  } catch { $fail++ }
}
Write-Output ('custom covers: ok=' + $ok + ' fail=' + $fail)
