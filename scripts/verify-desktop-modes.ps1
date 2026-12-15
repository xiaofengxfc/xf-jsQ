# 电脑端（xf-desktop）真实连接自检：不依赖界面的点击，直接跑内核链路。
#
# 做五件事：
#   1) 用全局代理跑一次真实连接，断言生成的 config.yaml 里没有国内直连规则
#      （设置里打开了「全局也直连国内」时反过来断言有 GEOIP,CN）；
#   2) 用规则代理再跑一次，断言既有域名清单也有 GEOIP,CN,DIRECT——库随安装包内置，
#      所以这条不再"看运气"；
#   3) 断言内置库真的被复制进了数据目录；
#   4) 两次都把系统代理原样还原（读注册表 ProxyEnable / ProxyServer 前后对比）；
#   5) 内核进程不残留。
#
# 用法：powershell -ExecutionPolicy Bypass -File scripts/verify-desktop-modes.ps1
# 说明：数据目录用 %APPDATA%\xf-accelerator\data 的副本，绝不写用户真实配置。

$ErrorActionPreference = 'Continue'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$exe = Join-Path $root 'target\debug\xf-desktop.exe'
$coreDir = Join-Path $root 'core'
$userData = Join-Path $env:APPDATA 'xf-accelerator\data'

if (-not (Test-Path $exe)) { throw "找不到 $exe，先跑 cargo build -p xf-desktop" }
if (-not (Test-Path $coreDir)) { throw "找不到内核目录 $coreDir" }
if (-not (Test-Path (Join-Path $userData 'nodes.json'))) { throw "用户数据里没有 nodes.json，无法测真实连接" }

$stamp = [DateTime]::Now.ToString('yyyyMMddHHmmss')
$temp = Join-Path $env:TEMP "xf-verify-$stamp"
$dataDir = Join-Path $temp 'data'
New-Item -ItemType Directory -Path $dataDir -Force | Out-Null
Copy-Item (Join-Path $userData 'nodes.json') (Join-Path $dataDir 'nodes.json') -Force
if (Test-Path (Join-Path $userData 'settings.json')) {
  Copy-Item (Join-Path $userData 'settings.json') (Join-Path $dataDir 'settings.json') -Force
}

$proxyKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Internet Settings'
function Read-Proxy {
  $item = Get-ItemProperty -Path $proxyKey -ErrorAction SilentlyContinue
  return @{ Enable = $item.ProxyEnable; Server = $item.ProxyServer }
}

$failures = 0
function Check($name, $condition, $detail) {
  if ($condition) {
    Write-Output "PASS  $name"
  } else {
    Write-Output "FAIL  $name  $detail"
    $script:failures += 1
  }
}

function Run-Mode([string]$label, [string]$flag, [string[]]$expectRule, [string[]]$expectNoRule) {
  $configPath = Join-Path $dataDir 'config.yaml'
  Remove-Item $configPath -ErrorAction SilentlyContinue
  $env:XF_DATA_DIR = $dataDir
  $env:XF_CORE_DIR = $coreDir
  $output = & $exe $flag '--system' '--no-measure' '--run' '3' 2>&1 | Out-String
  $exit = $LASTEXITCODE
  Write-Output "----- $label 输出（截断） -----"
  ($output -split "`r?`n" | Select-Object -First 14) | ForEach-Object { "  $_" }

  Check "$label 退出码为 0" ($exit -eq 0) "exit=$exit"
  Check "$label 打印了模式名" ($output -match "模式: $label") "未看到「模式: $label」"
  Check "$label 连上了内核" ($output -match '代理端口可用') "未看到「代理端口可用」"
  Check "$label 跑完了常驻循环" ($output -match '常驻循环结束') "未看到常驻循环结束"
  Check "$label 结束时已停止代理" ($output -match '已停止代理') "未看到「已停止代理」"

  $config = if (Test-Path $configPath) { Get-Content $configPath -Raw } else { '' }
  Check "$label 生成了 config.yaml" ($config.Length -gt 0) "文件缺失或为空"
  if ($expectRule) {
    foreach ($rule in $expectRule) {
      Check "$label 含 $rule" ($config -match [regex]::Escape($rule)) "规则里没有 $rule"
    }
  }
  if ($expectNoRule) {
    foreach ($rule in $expectNoRule) {
      Check "$label 不含 $rule" (-not ($config -match [regex]::Escape($rule))) "规则里不应出现 $rule"
    }
  }
  Check "$label 兜底规则正确" ($config -match 'MATCH,GAME') "缺少 MATCH,GAME"
  # 新特性：TUN/系统代理配置都要带域名嗅探与 DNS 分流策略（国内与境外各走各的 DoH）。
  Check "$label 启用域名嗅探" (($config -match '(?m)^sniffer:') -and ($config -match '(?m)^\s+enable: true')) "缺少 sniffer.enable"
  Check "$label DNS 分流策略" (($config -match '(?m)^\s+nameserver-policy:') -and ($config -match 'dns\.alidns\.com') -and ($config -match '#GAME')) "缺少 nameserver-policy 或国内/境外 DNS"
}

$before = Read-Proxy
Write-Output ("系统代理（测试前）: Enable=$($before.Enable) Server=$($before.Server)")

# 全局代理要不要有 GEOIP,CN 取决于设置里的「全局也直连国内」与「严格全局」，
# 硬写"一定没有"会在用户打开过开关的机器上误报。
# 同时在临时副本里注入一条已知自定义规则，验证它确实进了两种模式的规则表。
$settingsFile = Join-Path $dataDir 'settings.json'
$customRule = 'DOMAIN-SUFFIX,example.test,DIRECT'
$splitChina = $false
$strictGlobal = $false
if (Test-Path $settingsFile) {
  $settingsObj = Get-Content $settingsFile -Raw | ConvertFrom-Json
  $splitChina = $settingsObj.splitChina -eq $true
  $strictGlobal = $settingsObj.strictGlobal -eq $true
} else {
  $settingsObj = [pscustomobject]@{}
}
if ($settingsObj.PSObject.Properties.Name -contains 'customRules') {
  $settingsObj.customRules = @($customRule)
} else {
  $settingsObj | Add-Member -NotePropertyName customRules -NotePropertyValue @($customRule)
}
$settingsObj | ConvertTo-Json -Depth 20 | Set-Content -Path $settingsFile -Encoding UTF8

if ($splitChina -and -not $strictGlobal) {
  Run-Mode '全局代理' '--global' @('GEOSITE,cn', 'GEOIP,CN', $customRule) @()
} else {
  Run-Mode '全局代理' '--global' @($customRule) @('GEOIP,CN')
}
Run-Mode '规则代理' '--rule' @('DOMAIN-SUFFIX,cn,DIRECT', 'GEOSITE,cn', 'GEOIP,CN', $customRule) @()

# 内置库随安装包放在 core/ 里，启动时要被复制进数据目录。
# 单独列一项是为了把原因说清楚：库没复制成功时，规则代理那条 GEOIP,CN 断言也会一起失败。
Check '内置 GeoIP 库已复制到数据目录' (Test-Path (Join-Path $dataDir 'geoip.metadb')) `
  "数据目录里没有 geoip.metadb：确认 core/geoip.metadb 存在（npm run fetch-geoip）"
Check '内置 GeoSite 库已复制到数据目录' (Test-Path (Join-Path $dataDir 'geosite.dat')) `
  "数据目录里没有 geosite.dat：确认 core/geosite.dat 存在（npm run fetch-geosite）"

$after = Read-Proxy
Write-Output ("系统代理（测试后）: Enable=$($after.Enable) Server=$($after.Server)")
Check '系统代理已还原' (($before.Enable -eq $after.Enable) -and ($before.Server -eq $after.Server)) `
  "测试前 Enable=$($before.Enable)/$($before.Server)，测试后 Enable=$($after.Enable)/$($after.Server)"

# 收尾：内核进程不该残留
$leftover = Get-Process mihomo -ErrorAction SilentlyContinue
Check '没有残留内核进程' ($null -eq $leftover) "仍有 mihomo 进程：$($leftover.Id -join ',')"

Remove-Item $temp -Recurse -Force -ErrorAction SilentlyContinue
if ($failures -gt 0) {
  Write-Output "结果：$failures 项失败"
  exit 1
}
Write-Output '结果：全部通过'
