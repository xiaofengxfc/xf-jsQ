# 把清单生成脚本给出的封面裁剪计划执行掉：统一缩到 230px 宽，控制安装包体积。
param(
  [Parameter(Mandatory = $true)][string]$PlanPath,
  [int]$Width = 230
)
$ProgressPreference = 'SilentlyContinue'
Add-Type -AssemblyName System.Drawing
$plan = Get-Content -Path $PlanPath -Raw | ConvertFrom-Json
$done = 0
$failed = 0
foreach ($item in $plan) {
  try {
    if (-not (Test-Path $item.src)) { continue }
    $need = $true
    if (Test-Path $item.dst) {
      if ((Get-Item $item.dst).LastWriteTime -ge (Get-Item $item.src).LastWriteTime) { $need = $false }
    }
    if (-not $need) { continue }
    $parent = Split-Path -Parent $item.dst
    if ($parent) { New-Item -ItemType Directory -Force -Path $parent | Out-Null }
    $img = [System.Drawing.Image]::FromFile($item.src)
    $targetWidth = [Math]::Min($Width, $img.Width)
    $ratio = $targetWidth / [double]$img.Width
    $targetHeight = [int][Math]::Round($img.Height * $ratio)
    $bmp = New-Object System.Drawing.Bitmap -ArgumentList $targetWidth, $targetHeight
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $g.DrawImage($img, 0, 0, $targetWidth, $targetHeight)
    $bmp.Save($item.dst, [System.Drawing.Imaging.ImageFormat]::Jpeg)
    $g.Dispose(); $bmp.Dispose(); $img.Dispose()
    $done++
  } catch {
    $failed++
  }
}
Write-Output ('resized: ' + $done + ', failed: ' + $failed)