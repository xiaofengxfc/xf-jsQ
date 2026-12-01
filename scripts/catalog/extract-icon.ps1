# 提取 exe 自带图标，输出 base64 PNG。用于"装了但没有官方封面"的游戏。
param([Parameter(Mandatory = $true)][string]$Path)
$ProgressPreference = 'SilentlyContinue'
Add-Type -AssemblyName System.Drawing
try {
  $icon = [System.Drawing.Icon]::ExtractAssociatedIcon($Path)
  if ($null -eq $icon) { exit 0 }
  $bitmap = $icon.ToBitmap()
  $stream = New-Object System.IO.MemoryStream
  $bitmap.Save($stream, [System.Drawing.Imaging.ImageFormat]::Png)
  [Console]::Out.Write([Convert]::ToBase64String($stream.ToArray()))
} catch {
}
