# 用 appdetails 的 header_image 补齐封面。curl 对 appdetails 偶发挂住，这里改回 Invoke-WebRequest。
param(
  [string]$CacheDir = (Join-Path $PSScriptRoot "..\..\.cache\catalog"),
  [string]$AppIdsPath = ""
)
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$ua = @{ 'User-Agent' = 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0 Safari/537.36'; 'Accept' = 'application/json' }
$headersDir = Join-Path $CacheDir 'steam-headers'
New-Item -ItemType Directory -Force -Path $headersDir | Out-Null

$ids = New-Object System.Collections.Generic.List[string]
if ($AppIdsPath -and (Test-Path $AppIdsPath)) {
  foreach ($id in (Get-Content $AppIdsPath -Raw | ConvertFrom-Json)) { $ids.Add([string]$id) }
} else {
  $missingPath = Join-Path $CacheDir 'missing-appids.json'
  if (Test-Path $missingPath) { foreach ($id in (Get-Content $missingPath -Raw | ConvertFrom-Json)) { $ids.Add([string]$id) } }
}
$ids = @($ids | Select-Object -Unique)
Write-Output ('todo: ' + $ids.Count)

$ok = 0
$fail = 0
foreach ($appid in $ids) {
  $file = Join-Path $headersDir ($appid + '.jpg')
  if ((Test-Path $file) -and ((Get-Item $file).Length -gt 1000)) { continue }
  $imgUrl = $null
  try {
    $resp = Invoke-WebRequest -Uri ('https://store.steampowered.com/api/appdetails?appids=' + $appid + '&l=schinese') -UseBasicParsing -TimeoutSec 20 -Headers $ua
    $m = [regex]::Match($resp.Content, '"header_image"\s*:\s*"([^"]+)"')
    if ($m.Success) { $imgUrl = $m.Groups[1].Value.Replace('\/', '/') }
  } catch { }
  if ($imgUrl) {
    try {
      Invoke-WebRequest -Uri $imgUrl -UseBasicParsing -TimeoutSec 25 -Headers $ua -OutFile $file
      if ((Test-Path $file) -and ((Get-Item $file).Length -gt 1000)) { $ok++ } else { $fail++; Remove-Item $file -ErrorAction SilentlyContinue }
    } catch { $fail++; Remove-Item $file -ErrorAction SilentlyContinue }
  } else {
    $fail++
  }
  if (($ok + $fail) % 25 -eq 0) { Write-Output ('progress: ' + ($ok + $fail) + '/' + $ids.Count + ' ok=' + $ok + ' fail=' + $fail) }
}
Write-Output ('done: ok=' + $ok + ' fail=' + $fail + ' headers=' + (Get-ChildItem $headersDir -Filter *.jpg).Count)
