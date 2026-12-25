# XF Accelerator

基于 **mihomo（Clash.Meta）内核** 的节点代理客户端：Windows 原生桌面端（Rust + egui）与 Android 原生客户端（Kotlin + Compose + VpnService）。两端共用一套 Rust 核心（`xf-core`）：协议解析、订阅、配置生成、测速打分与配置规则只有一份实现，Android 通过 UniFFI 绑定调用。

> 0.8.8 起已移除游戏加速功能，客户端只保留「全局代理 / 规则代理」两种范围；早期的 Electron + 网页旧客户端代码已从仓库删除。

## 功能

### 代理与接管

- **两种范围**：全局代理（不做普通规则分流，除私网、系统探测与平台必需直连外全部走节点）与规则代理（按国内域名清单、GeoSite、GeoIP 分流，其余走节点）。
- **两种接管方式**：系统代理（普通权限，覆盖浏览器与商店）与 TUN（全局接管，需要管理员权限）；本地代理端口可在 1024–65535 内修改。
- **热切换**：已连接时在全局与规则之间切换，优先通过内核 `PUT /configs?force=true` 原地换规则，连接、隧道与累计时长都不中断；热重载失败才断开重建。建连选线、热切换与手动换节点都会关掉内核里的旧连接：不关的话浏览器和播放器手里的长连接还挂在原出口上，表现为「界面显示已连接、网页却打不开」。
- **单节点订阅**：只有一个节点（或只剩一条可用）时没有备选可换，线路出问题只能按原节点重建，日志会写清「已按原节点重建，未更换出口」，不会把重建报成一次成功的换线。
- **退出还原**：退出时还原系统代理；连接自愈（心跳、网络指纹变化、内核退出）失败放弃时同样还原，不留一个指向空端口的系统代理。启动时会核对注册表里的代理地址是否正是上次写入的那一个——用户自带别的本地代理（例如另一个客户端监听 `127.0.0.1:2080`）时不会被误认成我们留下的死端口而被旧备份覆盖。
- **改设置失败会回滚**：改端口/改接管方式需要重建连接，新设置起不来时（端口被占、内核拒绝）会自动恢复到原设置并继续用原设置建连，不会把一条好连接留在「已断开」。

### 订阅与节点

- **订阅格式**：Base64 节点列表与 Clash YAML；支持多条订阅的导入、刷新、删除。
- **自动更新订阅**：两端都可在设置里开启/关闭并按间隔（30 分钟～24 小时）自动刷新到期订阅；节点未变化时只更新流量/到期信息，不打断当前连接，节点变化时桌面端重建连接、手机端优先热重载配置保持隧道。刷新或自动更新撞上测速时会先停掉当前测速，改完订阅再按新节点重新测速。
- **全协议**：Hysteria2、VLESS（WS / gRPC / Reality）、VMess、Trojan、Shadowsocks、SSR、TUIC、SOCKS5、HTTP。
- **机场信息条目过滤**：`剩余流量：…`、`套餐到期：…` 这类假节点在导入时丢弃，不参与测速与选路。
- **流量与到期展示**：订阅列表显示已用 / 总量 / 剩余流量与到期时间，数值来自订阅响应头 `subscription-userinfo`；响应头缺失时用被过滤的信息条目原文兜底。旧订阅无需重新导入，下次刷新即可拿到完整数值。
- **实时状态**：两端首页显示上行/下行速率与内核当前活跃连接数（来自 mihomo `/connections`），连接断开后归零。
- **测速**：启动预热（未接管前用临时内核全表测速）、并发滚动测速、失败补测；用户可随时停止。
- **自动选路**：新线路领先 20ms 且 20%、按探测轮次连续两轮确认（明显领先时几秒内补一次确认探测）、两次换线间隔至少 30 秒、十分钟内回头需 1.5 倍门槛；换线只让新连接走新出口，不重载配置、不断开已有连接。手动选节点即锁定，选「自动选择」解锁。
- **节点列表**：搜索匹配名称 / 类型 / 地址，支持延迟优先排序与「仅显示可用」筛选；收藏的节点固定在最前。两端排序与筛选规则共用 `xf-core`，收藏分别保存在桌面端 `data/favorites.json` 与 Android 应用偏好中，改收藏不触发内核重载。
- **稳定探测**：单次超时不会立刻抹掉延迟统计；后台测速在连接后静默期或大流量占用时跳过。

### 规则分流

- **国内直连（规则代理）**：国内域名清单 + 国内大流量清单（视频 / 下载 / 商店 CDN）；数据目录有可用数据库时追加 `GEOSITE,cn,DIRECT` 与 `GEOIP,CN,DIRECT` 兜底。全局代理不做普通规则分流，但同样保留私网、离线探测与平台必需（如 Android Play 国内缓存）直连。
- **DNS 基础设施策略**：两种模式下 `localhost` / `.lan` / `.local` 交给系统解析，系统联网探测域名走国内 DNS；规则代理另外对国内直连域名走国内 DoH、其余域名经节点解析，全局代理的普通域名全部经节点解析。
- **GeoSite / GeoIP 库随包内置**：安装包与 APK 各带一份 `geosite.dat` / `geoip.metadb`，启动时复制到数据目录并校验；缺库时自动退回只用域名清单，避免内核现场下载卡到启动超时。
- **DNS 分流**：规则代理下国内域名与直连域名走国内 DoH，其余域名经 `#GAME` 代理组走境外 DoH；全局代理的普通域名全部经节点解析，仅上面的基础设施域名保留本地策略。
- **域名嗅探**：TUN 下从 HTTP / TLS / QUIC 嗅出域名，让只拿到 IP 的连接也能命中域名规则。
- **自定义规则**：配置文件中的 `customRules` 仍由核心校验并进入规则代理的规则表；设置界面不再显示入口。全局代理不做普通规则分流。

### 桌面端（Windows）

- 5 个页面：**代理 / 节点 / 订阅 / 设置 / 日志**。
- 托盘图标：菜单显示当前状态、可断开代理，左键打开主界面；点关闭收进托盘继续运行。
- 使用管理员权限启动时支持 TUN；设置页检测更新并给出更新日志与发布页链接。
- 累计加速时长落盘，异常退出后下次启动补账。
- 无界面模式用于自检与排障：`xf-desktop --headless --global|--rule|--system|--tunnel [--run 秒]`，完整参数见 `--help`。

### Android

- 3 个页面：**代理 / 节点 / 设置**；VpnService 全局接管。
- 通知栏前台服务实时显示状态与当前线路；支持下拉快捷设置磁贴一键开关。
- 后台自动选路与自愈循环、切网检测；本机已有 `tun2socks` 与 `mihomo` 内核。
- 应用内检查更新、下载 APK 并引导覆盖安装（需允许安装未知应用）。

## 目录

```
crates/
  xf-core/      协议解析、订阅、配置生成、延迟统计与选路、累计时长（两端共用）
  xf-net/       GeoIP / GeoSite 库校验与落盘、GitHub 更新检查
  xf-mihomo/    mihomo 进程管理与控制接口客户端
  xf-win/       系统代理、网卡/网络指纹、进程、单实例、管理员提权
  xf-desktop/   桌面端界面（eframe/egui）、托盘、引擎与调度
  xf-ffi/       暴露给 Android 的 UniFFI 接口
android/        Android 客户端（Kotlin + Compose）
installer/      Windows NSIS 安装脚本
scripts/        取内核与数据库、Android 构建/单测、校验脚本
core/           运行时下载的 mihomo / wintun / GeoIP / GeoSite（不入库）
```

## 开发

### Rust 端

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

桌面端运行与打包：

```bash
npm run fetch-core                    # 取 mihomo.exe、wintun.dll 与内置数据库
cargo build --release -p xf-desktop
makensis -INPUTCHARSET UTF8 /DVERSION=0.9.3 /DROOT=<仓库路径> installer/xf-accelerator.nsi
```

### Android 端

需要 Rust `aarch64-linux-android` 目标、Android NDK 与 `cargo-ndk`；SDK 路径在 `android/local.properties` 或 `ANDROID_HOME`。

```bash
npm run fetch-android-core
npm run fetch-geoip -- --android
npm run fetch-geosite -- --android
node scripts/build-android-ffi.mjs    # 交叉编译 .so 并生成 Kotlin 绑定
node scripts/test-android.mjs         # gradlew :app:testDebugUnitTest
npm run dist:android                  # 构建 release APK
```

### 数据库

`geoip.metadb` 与 `geosite.dat` 不入库：打包前用 `npm run fetch-geoip [-- --android]`、`npm run fetch-geosite [-- --android]` 拉取到 `core/` 或 APK assets。发布流程（`git push vX.Y.Z` 标签）由 `.github/workflows/release.yml` 构建 Windows 安装包与 Android APK 并发布到 GitHub Release。

## 数据目录

- 桌面端：`%APPDATA%\xf-accelerator\data`（可用 `XF_DATA_DIR` 覆盖），包含设置、节点、订阅、日志、配置与数据库。
- Android：应用私有目录 `filesDir/mihomo`，订阅与偏好保存在应用 SharedPreferences。
- 控制接口只监听 `127.0.0.1`，每次启动随机生成 secret；订阅链接与节点凭据不要提交到仓库。

## 安全说明

- 控制接口仅本机可访问，不对局域网开放。
- TUN 模式需要管理员权限（桌面端）或系统 VPN 授权（Android）；请只使用自己信任的订阅。
- 节点是否可用取决于机场本身；连续超时的节点会被标记为不可用。
