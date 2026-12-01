# 抓 Steam 公开数据，供 build-catalog.mjs 生成内置游戏清单。
# 只用匿名、无需登录的商店接口，抓完缓存到 .cache/catalog/，重跑不会重复下载。
# 用 curl.exe 而不是 Invoke-WebRequest：个别 CDN 会把连接挂住，curl 的 --max-time 才是硬超时。
param(
  [string]$CacheDir = (Join-Path $PSScriptRoot "..\..\.cache\catalog"),
  [int]$Pages = 6,
  [int]$PageSize = 100
)
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$curl = Join-Path $env:SystemRoot 'system32\curl.exe'
if (-not (Test-Path $curl)) { $curl = 'curl.exe' }
$ua = 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0 Safari/537.36'

New-Item -ItemType Directory -Force -Path $CacheDir | Out-Null
$headersDir = Join-Path $CacheDir 'steam-headers'
New-Item -ItemType Directory -Force -Path $headersDir | Out-Null

function Fetch-Url([string]$url, [string]$outFile, [int]$timeout = 30) {
  if ((Test-Path $outFile) -and ((Get-Item $outFile).Length -gt 200)) { return $true }
  & $curl -s -L --max-time $timeout --retry 1 -A $ua -o $outFile $url | Out-Null
  if ((Test-Path $outFile) -and ((Get-Item $outFile).Length -gt 200)) { return $true }
  Remove-Item $outFile -ErrorAction SilentlyContinue
  return $false
}

$tagsPath = Join-Path $CacheDir 'steam-tags.json'
if (Fetch-Url 'https://store.steampowered.com/tagdata/populartags/schinese' $tagsPath 30) {
  Write-Output 'tags: ok'
} else {
  Write-Output 'tags: ERROR'
}

$appids = New-Object System.Collections.Generic.List[string]
for ($i = 0; $i -lt $Pages; $i++) {
  $start = $i * $PageSize
  $pagePath = Join-Path $CacheDir ('steam-page-' + $start + '.json')
  $url = 'https://store.steampowered.com/search/results/?query&filter=globaltopsellers&infinite=1&cc=cn&l=schinese&start=' + $start + '&count=' + $PageSize
  if (Fetch-Url $url $pagePath 40) { Write-Output ('page ' + $start + ': ok') } else { Write-Output ('page ' + $start + ': ERROR'); continue }
  try {
    $json = Get-Content $pagePath -Raw | ConvertFrom-Json
  } catch { continue }
  $html = [string]$json.results_html
  if (-not $html) { continue }
  foreach ($m in [regex]::Matches($html, 'data-ds-appid="(\d+)"')) { $appids.Add($m.Groups[1].Value) }
}

$unique = @($appids | Select-Object -Unique)
Write-Output ('appids: ' + $unique.Count)

# 封面：优先 header.jpg（460x215）；新版商店条目没有这个格式，就用 appdetails 的 header_image 兜底。
$coverPatterns = @(
  'https://cdn.akamai.steamstatic.com/steam/apps/{0}/header.jpg',
  'https://cdn.cloudflare.steamstatic.com/steam/apps/{0}/header.jpg',
  'https://cdn.akamai.steamstatic.com/steam/apps/{0}/capsule_231x87.jpg'
)
$done = 0
$failed = 0
$fallback = 0
foreach ($appid in $unique) {
  $file = Join-Path $headersDir ($appid + '.jpg')
  if ((Test-Path $file) -and ((Get-Item $file).Length -gt 1000)) { continue }
  $ok = $false
  foreach ($pattern in $coverPatterns) {
    $url = [string]::Format($pattern, $appid)
    & $curl -s -L --max-time 20 -A $ua -o $file $url | Out-Null
    if ((Test-Path $file) -and ((Get-Item $file).Length -gt 1000)) { $ok = $true; break }
  }
  if (-not $ok) {
    $detailPath = Join-Path $CacheDir ('appdetails-' + $appid + '.json')
    $detailUrl = 'https://store.steampowered.com/api/appdetails?appids=' + $appid + '&l=schinese'
    if (Fetch-Url $detailUrl $detailPath 25) {
      $text = Get-Content $detailPath -Raw
      $m = [regex]::Match($text, '"header_image"\s*:\s*"([^"]+)"')
      if ($m.Success) {
        $imgUrl = $m.Groups[1].Value.Replace('\/', '/')
        & $curl -s -L --max-time 20 -A $ua -o $file $imgUrl | Out-Null
        if ((Test-Path $file) -and ((Get-Item $file).Length -gt 1000)) { $ok = $true; $fallback++ }
      }
    }
  }
  if ($ok) {
    $done++
    if ($done % 50 -eq 0) { Write-Output ('headers: ' + $done) }
  } else {
    $failed++
    Remove-Item $file -ErrorAction SilentlyContinue
  }
}
Write-Output ('headers new: ' + $done + ', via appdetails: ' + $fallback + ', failed: ' + $failed + ', cached: ' + (Get-ChildItem $headersDir -Filter *.jpg).Count)
