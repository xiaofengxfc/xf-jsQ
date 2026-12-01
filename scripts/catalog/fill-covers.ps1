# 用 appdetails 接口补齐缺失的 Steam 封面（只抓一次 header_image，不再试三个 CDN 路径）。
param([string]$CacheDir = (Join-Path $PSScriptRoot "..\..\.cache\catalog"))
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$curl = Join-Path $env:SystemRoot 'system32\curl.exe'
if (-not (Test-Path $curl)) { $curl = 'curl.exe' }
$ua = 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0 Safari/537.36'
$headersDir = Join-Path $CacheDir 'steam-headers'
New-Item -ItemType Directory -Force -Path $headersDir | Out-Null
$missingPath = Join-Path $CacheDir 'missing-appids.json'
$missing = Get-Content $missingPath -Raw | ConvertFrom-Json
$ok = 0
$fail = 0
foreach ($appid in $missing) {
  $file = Join-Path $headersDir ($appid + '.jpg')
  if ((Test-Path $file) -and ((Get-Item $file).Length -gt 1000)) { continue }
  $detailPath = Join-Path $CacheDir ('appdetails-' + $appid + '.json')
  $detailUrl = 'https://store.steampowered.com/api/appdetails?appids=' + $appid + '&l=schinese'
  & $curl -s -L --max-time 20 -A $ua -o $detailPath $detailUrl | Out-Null
  $imgUrl = $null
  if ((Test-Path $detailPath) -and ((Get-Item $detailPath).Length -gt 20)) {
    $text = Get-Content $detailPath -Raw
    $m = [regex]::Match($text, '"header_image"\s*:\s*"([^"]+)"')
    if ($m.Success) { $imgUrl = $m.Groups[1].Value.Replace('\/', '/') }
  }
  if ($imgUrl) {
    & $curl -s -L --max-time 20 -A $ua -o $file $imgUrl | Out-Null
    if ((Test-Path $file) -and ((Get-Item $file).Length -gt 1000)) { $ok++ } else { $fail++; Remove-Item $file -ErrorAction SilentlyContinue }
  } else {
    $fail++
  }
  if (($ok + $fail) % 25 -eq 0) { Write-Output ('progress: ' + ($ok + $fail) + '/' + $missing.Count + ' ok=' + $ok + ' fail=' + $fail) }
}
Write-Output ('done: ok=' + $ok + ' fail=' + $fail + ' total=' + (Get-ChildItem $headersDir -Filter *.jpg).Count)
