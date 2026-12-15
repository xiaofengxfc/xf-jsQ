<!-- 本文档只描述这一版的改动，发下一版前请重写或删掉：CI 会把它原样当作 Release 正文；
     手机端的更新弹窗也取这里的正文。写给看人的内容别放进注释里。 -->

# XF Accelerator 0.8.9

这一版把规则代理补齐：GeoIP 与 GeoSite 库随安装包内置，支持自定义规则、DNS 分流、域名嗅探与全局/规则热切换；两端订阅列表显示流量与到期，节点列表支持延迟排序、仅可用筛选和收藏置顶，首页新增活跃连接数，并加快自动换线、修复手机端设置样式。

## 主要变化

- **GeoIP 与 GeoSite 库随安装包内置。** Windows 安装包和 APK 各带一份 `geoip.metadb`、`geosite.dat`，首次启动复制到数据目录并校验；缺库或库损坏时自动退回域名清单，不让内核现场下载卡住启动。
- **规则代理升级。** 补上 `GEOSITE,cn` 兜底、DNS 分流（国内域名走国内 DoH，其余域名经代理组走境外 DoH）、TUN 下从 HTTP / TLS / QUIC 嗅出域名，以及已连接时全局/规则代理原地热切换，不重载配置、不断开现有连接。
- **自定义规则。** 两端设置页支持每行一条「类型,值,目标」，覆盖 `DOMAIN`、`DOMAIN-SUFFIX`、`DOMAIN-KEYWORD`、`DOMAIN-REGEX`、`IP-CIDR`、`IP-CIDR6`、`PROCESS-NAME`、`PROCESS-PATH-WILDCARD`、`GEOSITE`、`GEOIP`；保存前由共用核心校验，并支持输入域名或 IP 离线判断会命中哪条规则（依赖内核数据库的规则只作提示）。
- **订阅流量与到期。** 订阅列表展示已用 / 总量 / 剩余流量与到期时间，数据来自 `subscription-userinfo` 响应头，缺失时用被过滤的信息条目原文兜底；旧订阅无需重新导入，下次刷新即可拿到完整数值。
- **节点列表增强。** 支持按延迟排序、「仅显示可用」筛选与收藏置顶；排序与筛选规则两端共用 `xf-core`，收藏分别保存在桌面端 `data/favorites.json` 与 Android 应用偏好中，改收藏不触发内核重载。
- **首页显示活跃连接数。** 两端首页读取内核 `/connections`，显示当前活跃连接数并与流量采样合并；连接断开后归零。
- **自动换线更快更稳。** 换线确认改为按探测轮次计数，明显领先的候选提前补一次确认探测，两次换线间隔缩短到 30 秒；换线只让新连接走新出口，不重载配置、不断开已有连接。
- **手机端设置页修复。** 代理模式卡片等高，统一开关设置行与输入框样式，修复严格全局和规则输入框显示；自定义规则保存前校验与规则测试同步补齐。
- **清理旧客户端代码。** 删除旧 Electron / JS 客户端与游戏资源，CI 补 Android JVM 单测；桌面端模式自检脚本覆盖自定义规则、DNS 分流与域名嗅探。

## 验证

- Rust workspace 234 项、Android JVM 37 项测试全部通过；`cargo clippy --workspace --all-targets -- -D warnings`、`cargo fmt --check` 与代码规范检查通过。
- 电脑端安装包约 20.9 MB：`xf-desktop.exe` 的 FileVersion / ProductVersion 均为 0.8.9，内置 `core/mihomo.exe`、`core/wintun.dll`、`core/geoip.metadb`、`core/geosite.dat`。
- 手机端 release 包约 32.8 MB：versionName 0.8.9 / versionCode 8009 / arm64-v8a，R8 混淆与资源压缩通过，包内含 `assets/geoip.metadb`、`assets/geosite.dat` 与三份原生库。

## 安装说明

- 电脑端安装包会先静默卸掉旧版客户端再装新版，`%APPDATA%\xf-accelerator` 里的订阅、设置与累计时长保留。
- 手机端 APK 与 0.8.8 及更早版本使用同一把 release 证书签名（由 CI 出包），可直接覆盖安装，订阅与节点保留。
