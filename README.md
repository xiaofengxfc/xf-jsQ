# XF Accelerator

基于 **mihomo（Clash.Meta）内核** 的节点游戏加速器。主页是类似 UU 的游戏库：选择游戏、一键加速、自动找路径、直接启动；设置页负责订阅、节点测速和自动选路。

## 三个页面

- **主页 `/`**：游戏库。搜索/分类浏览游戏，选中后开始加速或启动游戏。
- **代理 `/proxy`**：VPN 式大圆圈。点击圆圈连接全局代理，再点一次断开。
- **设置 `/settings`**：节点控制台。订阅导入、节点测速、自动选路、模式切换、本地端口、内核与日志。

## 功能

- **启动即可用**：打开控制台后逐条回填节点延迟（132 个节点实测约 50 秒，178 个约 70 秒；全表耗时基本就是 节点数 ÷ 并发数），主目标不通的节点当场换备选目标补测，首个样本超时就直接放弃剩余样本；16 个并发位滚动推进（谁先测完谁补下一个，一条死线路不再拖住整批），点「停止加速」立刻收手；连接后默认每 5 分钟测一批 40 条（当前线路 + 没测过的 + 历史最优 + 轮转补足），其余时间把当前线路与两条最优候选放在同一批里并发探测（对照落在同一时刻），游戏进行中暂停后台测速
- **568 款内置游戏库**：国内网游（英雄联盟、穿越火线、DNF、魔兽世界、剑网3、原神、星铁、绝区零、鸣潮……）+ Steam 热销榜自动抓取的 447 款，带中文分类与封面；手机上另有 38 款手游清单
- **只显示已安装的游戏**：清单用来识别游戏、补名字/分类/封面，列表只列本机已安装/已下载的那些；没有官方封面的已安装游戏用 exe 自带图标兜底
- **本机游戏扫描**：扫描所有 Steam 库的 `appmanifest_*.acf` 与 `steamapps/common`，本机下载了但不在清单里的游戏也会出现在列表（可手动指定路径）；手机端扫描已安装应用，清单外的游戏同样能加速
- **Steam 游戏经 Steam 启动**：解析 appmanifest 拿到 appid，用 `steam://rungameid/<appid>` 让 Steam 自己拉起游戏；客户端以管理员跑 TUN 时也不会把游戏变成管理员进程，避免 "This game requires you to be logged into Steam while playing"
- **官方图标**：Steam 库官方封面、Steam 官方标志，以及 Riot / 米哈游官方图标；游戏卡片不再使用文字占位
- **自动找路径**：Steam 库、注册表、常见安装目录自动探测；找不到时弹窗选择 exe，路径保存到本机
- **范围由入口决定**：游戏页点加速只加速选中的那个游戏（按进程/域名分流，其他流量直连）；代理页点加速是全局代理。没有"加速范围"开关，也不用在设置里选来选去
- **按区服加速**：游戏卡片上先选区服（国服 / 亚服 / 美服 / 欧服 / 台服 / 韩服 / 日服 / 东南亚服……），加速只在这个区服的节点里挑线路，区外节点再快也不会被自动切过去——这是加速器和梯子的区别。国服游戏而订阅里没有国内节点时，界面直接写明「无需加速」并拦住那次建连，不把国服流量绕去香港。两端一致：电脑端胶囊在游戏详情里，手机端在游戏页列表上方；节点选择弹窗/抽屉把区外节点标「非本区」。区服表与节点区域识别在 `shared/server-regions.js`，手机端由 `npm run sync-shared` 生成 `assets/www/regions.json` 给 Kotlin 读，两边不会各写一套关键词。出口区域按节点名判定（香港/东京/洛杉矶/新加坡/沪日……同一个机场几十个节点常共用同一个入口 IP，只能按名字认），中转链路写「入口 出口」时取出口
- **只加速选中的游戏**：按游戏进程（如 `cs2.exe`）分流，Steam 平台额外按域名分流，其他流量直连；Steam 游戏按 appid 认安装目录，没写进程名的游戏在识别到 exe 后自动补进白名单
- **TUN / 系统代理双模**：TUN 需要管理员权限；系统代理适合商店、社区和下载
- **本地端口可编辑**：设置页可修改 1024–65535 的本地代理端口，保存后自动重启内核
- **全协议节点**：Hysteria2、VLESS（WS / gRPC / Reality）、VMess、Trojan、Shadowsocks、SSR、TUIC、SOCKS5
- **两种订阅格式**：Base64 节点列表、Clash YAML
- **自动选路（换线不拆对局）**：当前线路每 60 秒轻量探测（同时刷新两条最优候选，换线判断不吃几分钟前的旧数据）+ 每 5 分钟一批后台测速；换线要同时满足领先 20ms 且 20%、连续两轮确认（两次确认至少隔 45 秒）、距上次换线超过 90 秒，刚换走的线路十分钟内回头要 1.5 倍门槛；游戏运行中不再一刀切地"只探当前线路"：每到一个间隔测一小批 8 条候选（探测走别的节点，不碰游戏那条连接），换不换看内核 `/connections` 里 GAME 分组上有没有对局流量——对局流量正在跑就保持，等大厅/加载这种没有对局流量的窗口再换（对局结束后 5～15 秒内落地），除非当前线路已经烂到不能玩（>300ms 且比候选慢 3 倍）。实测内核换组不拆已建立的连接，真正的风险是游戏新开的会话换了出口 IP，所以判据是"此刻有没有对局流量"而不是"游戏进程在不在"
- **探测不误伤线路**：探测按主目标 + 两个备选目标逐个试，连续两次心跳都失败才换线（以前一次超时就把玩家搬走）；一轮测速没测通也不当场判死——线路先留着上一轮的延迟给界面显示，只把分数作废让它不再被自动选路挑中，连续两轮都没通才标成不可用（以前一次超时就把延迟、抖动、样本全抹掉，当前线路当场变灰、选路按「救」立刻换走）；单次探测按权重并入已有统计，不把上一轮的抖动与丢包抹平，线路突然快/慢三倍以上才按新样本重开；后台批量测速跑到一半用户开了游戏，剩下的批次直接结束，已测结果保留
- **全局代理国内直连**：默认国内站点与 Steam 下载 CDN 直连，不占用节点带宽；设置里可以关掉
- **Google Play 下载直连国内缓存**：手机的全局加速下，Google 会把 Play 下载 302 到国内缓存 gvt1-cn.com；手机端把这段（203.208.32.0/19）改为直连，下载不再绕境外节点卡住
- **崩溃恢复**：退出时自动还原系统代理

## 快速开始

要求：Windows 10/11，Node.js 20+。

1. 双击 `start.bat`（普通权限）或 `start-admin.bat`（TUN 模式，会弹 UAC）。如果之前开过旧版本控制台，`start-admin.bat` 会自动关闭旧实例并启动新版。
2. 首次使用先进入「设置」，粘贴订阅链接，点"导入节点"。
3. 回到主页，游戏库会显示各游戏是否已找到安装路径。
4. 选中游戏，点"开始加速"；路径缺失时会弹窗让你选择 exe。
5. 加速成功后点"开始游戏"直接启动。

启动时程序会自动测速并选择最低延迟节点；主页右上角可以手动切换节点。

## Windows 客户端

```bash
npm run dist:win
```

生成 `dist/XF-Accelerator-Setup-0.5.0.exe`。安装包内置 mihomo 内核，启动时自动检查 GitHub Releases；有新版本时弹窗展示 release notes，按钮从左到右是「稍后更新」「下载应用」。点「下载应用」后静默安装并自动重启，重启后展示一次新版本介绍。检测和下载更新时，如果全局代理已连接，会走本机代理端口；连接代理后如果之前检测失败，会立即重试。

## Android 客户端

安卓端是独立原生客户端（Kotlin + WebView + mihomo Android 内核 + VpnService），支持订阅导入、节点测速、手动/自动选节点和全局加速。

区服同样可用：游戏页选中游戏后出现「区服」胶囊，点加速时把区服交给原生，原生只在区内节点里选线、并让自动选路/换线/健康检查都只在区内进行；国服又没有国内节点时直接提示「无需加速」，不建 VPN。加速页和通知栏/磁贴也会显示当前区服。

手机端的加速范围同样按入口区分：游戏页点「立即加速」只加速选中的那一个游戏，其它应用直连；代理页（VPN 圆圈）和控制中心磁贴是全局代理。

手机控制中心（下拉快捷设置）可以添加 **XF 加速** 磁贴：点一下开 / 关加速，不用打开 App。磁贴副标题显示当前状态（未加速 / 连接中… / 加速中 · 节点名）。第一次点按时如果还没授权过 VPN，会自动打开 App 走系统授权页，授权成功后直接连上。长按磁贴直接打开 App。

```bash
npm run fetch-android-core   # 下载 mihomo Android 内核到 jniLibs
npm run dist:android         # 生成 release APK
```

产物：`android/app/build/outputs/apk/release/app-release.apk`（arm64-v8a，Android 8.0+）。

自动更新流程与桌面端一致：启动后检测 GitHub Release，弹窗展示更新介绍，底部左侧「稍后更新」、右侧「下载应用」。下载完成后先检查「安装未知应用」权限：没有权限时弹窗引导去系统设置；允许后拉起系统安装器覆盖安装，安装完成再次打开客户端会展示新版本介绍。

当前仓库如果是私有的，匿名请求读不到 Release：可以在客户端「设置 → GitHub Token」里填一个只读 Token；公开仓库不需要填。

## 自动更新与发布

推送 `v0.5.0` 这类 tag 会触发 `.github/workflows/release.yml`，同时构建 Windows NSIS 安装包和 Android APK，并把以下文件发布到同一个 GitHub Release：

- `XF-Accelerator-Setup-0.5.0.exe` + `latest.yml` + blockmap（electron-updater 使用）
- `app-release.apk`（Android 客户端使用）

Windows 端使用 electron-updater 的 GitHub provider；Android 端直接请求 GitHub Releases API。两端都会在全局代理连接后重试检测，避免进入程序时没有 VPN、连不上 GitHub 的情况。

发布前需要在仓库 `Settings → Secrets and variables → Actions` 配置 Android 签名：`ANDROID_KEYSTORE_BASE64`（keystore 文件的 Base64）、`ANDROID_KEYSTORE_PASSWORD`、`ANDROID_KEY_ALIAS`、`ANDROID_KEY_PASSWORD`。keystore 本身不提交到仓库。

## 游戏列表

游戏库界面按 biubiu 加速器的布局做：电脑端是「左侧竖排游戏栏 + 右侧游戏大图舞台」；手机端是「搜索 + 分类胶囊 + 竖排大卡片」（游戏封面做底图，左侧图标与名称，右侧加速胶囊）。配色从 biubiu 的暗色换成本项目的白色主题。加速后两端都进入白色全屏加速页：顶部游戏名、中间光球、卡片里是引擎、网络与时长、实时延迟与丢包率、网络走势，底部「停止加速 / 打开游戏」。游戏列表只显示本机已安装的游戏；清单里的其它游戏只作为识别线索存在。

游戏清单不再是手写数组：`shared/games-catalog.json` 是两端共用的唯一源，由 `npm run build:catalog` 生成——种子清单（`scripts/catalog/seed-games.mjs`，国内网游/手游/已知进程名）+ Steam 热销榜（`scripts/catalog/fetch-steam.ps1` 抓商店公开数据与封面，缩到 230px 存在 `public/game-covers/`）。重跑用缓存，离线可用 `npm run build:catalog -- --offline`。

「适配一款游戏」在代码里是两件事：**能被认出来**（Steam appid / steamFolders / pathHints / 注册表 / 手动选 exe）和**进程名进分流规则**。清单里没写 exe 的游戏（Steam 抓来的 400 多款）装上后，识别到的 exe 会自动补成进程名，所以不需要给每款游戏人工维护进程名。手机端清单只同步 android 那一半到 `assets/www/catalog.json`，清单里的条目按包名或应用名匹配已装应用，清单外的已装游戏按 `pkg:<包名>` 进列表。图标优先级：官方封面（local `public/game-covers`）→ 旧版官方图标（`public/game-icons`）→ exe 自带图标（桌面端现取）。

Steam 平台本身作为"Steam 平台"条目，加速的是 Steam 客户端，不是单个游戏。

两端的列表渲染、筛选和「加速中」判定共用 `shared/` 下的模块（手机端用 `npm run sync-shared` 同步副本，`npm test` 会检查副本有没有漂移）。

## 测速与选路原理

```
订阅 ──► 节点列表 ──► mihomo 内核（本地 127.0.0.1:7890）
                           │
                     /proxies/{name}/delay
                           │  通过该节点请求测速目标
                           ▼
                    avg / min / jitter / loss
                           │
                     score = avg + jitter×1.5 + loss×800
                           │
                     SwitchGuard（领先门槛 + 连续确认 + 换线冷却 + 游戏中保持）
                           ▼
                    GAME 组切换到最优节点
```

**为什么不能只 ping 节点 IP**：同一机场的多个 VLESS 节点常常共用同一个 CDN 入口域名和 IP，只有 SNI/Host 不同。ping 这个 IP 对所有节点结果一样，区分不出线路好坏；只有"通过节点实际发一次请求"才能测到入口 + 出口的完整链路。

### 自动换线为什么要这么保守

换一次线 = 把这条连接上的所有会话重来一遍。浏览器里只是一次重连，游戏里就是掉线重连、甚至被判逃跑。所以自动选路不是"谁快换谁"：

- **领先门槛**：新线路至少快 20ms 且快 20% 才值得考虑，几毫秒的差别多半是抖动。
- **连续确认**：当前线路被明显更快的线路压过，要在两轮间隔至少 45 秒的评估里都成立才算数；同一轮测速里的首批、补测、收尾多次选路不会被算成"连续两轮"。确认的是"该换"这件事，不是某一个节点名——两条只差几毫秒的候选轮流当第一时，按名字清零会让自动换线永远凑不满两轮，表现就是"明明有快一倍的节点却一直不换"。
- **评估时机**：每 60 秒的轻量轮（当前线路 + 两条最优候选，同一时刻并发探测）也会判一次换不换，不必等到 5 分钟一批的后台测速；建连时若用户没手动锁定线路，直接选已知最快的一条，而不是"上次记住的那条"；电脑端打开客户端就先用临时内核把全表测一遍（不碰系统代理），这样点加速那一刻手里已经有延迟数据。
- **机场信息条目不算线路**：订阅里常混着 `剩余流量：968.02 GB`、`套餐到期：长期有效` 这类假节点，它们往往指向真实入口、测速能通，甚至可能比真线路还快。导入时就丢掉（两端同一份判定 `is_info_entry`），否则自动选路会把当前线路切到「套餐到期」上。
- **换线冷却**：两次自动换线之间至少隔 90 秒，冷却期里测出来的更优线路只记录、不切换。
- **回头门槛**：刚被换走的线路十分钟内要重新赢回来，需要 1.5 倍的领先幅度，避免 A→B→A 来回跳。
- **游戏中保持线路**：加速的游戏进程在跑时只探当前线路，不为速度换线；只有当前线路已经烂到不能玩（>300ms 且比候选慢 3 倍）才允许换走。救援换线（当前线路探测失败、换一条还能用的）不受这些限制——那是"救"而不是"优化"。
- 电脑端能识别游戏进程，所以有"游戏中保持"这一条；手机端拿不到前台游戏状态，靠前面的确认 + 冷却把抖动压下去。两端是同一套参数：电脑端在 `crates/xf-core/src/session.rs` 的 `SwitchGuard`，手机端在 `SwitchGuard.kt`（旧版 Electron 客户端在 `src/latency.js` 的 `AutoSelector`）。

被暂缓的换线会写一行日志（「暂不自动换线（游戏正在运行，保持当前线路）：候选 … 为 …ms」），同一原因只记一次，日志里能看出不是没测、是故意没换。

### 区服怎么决定线路

```
选中的游戏 ──► 区服（genshin/asia）
                 │
        区服表 shared/server-regions.js
                 │  target=asia → 候选区域 [香港, 台湾, 日本, 韩国, 新加坡]
                 ▼
        节点名 → 出口区域（nodeRegion）
                 │
        区内节点 ──► 测速选最快（自动切换只在区内）
                 │
        区内没节点 ──► 借用现有最快线路，界面标「无区内线路」
        国服没国内节点 ──► 直连（拦住建连，提示无需加速）
```

区服还带该区服自己的域名（例如原神国服 `mihoyo.com`、国际服 `hoyoverse.com`），这些域名和游戏进程一起进分流规则，所以加速国际服不会把国服登录域名也塞进节点。区服表里没有的游戏（单机、社区服、Steam 上的大多数）不显示区服选择，行为与以前一致：全局测速选最快。

手机端的规则始终是 `MATCH,GAME`（VPN 只把选中的游戏放进隧道），所以区服在手机上只决定候选节点，不额外加区服域名规则；电脑端才需要按域名补规则。

「出口区域」只认节点名，不认 server/IP：同一机场的节点经常共用一个入口域名，按 IP 判会把整片节点都判成同一个地区。`CN2 GIA` 这类线路代号也会被排除——它们多半落在美国，不是国内出口；`CN 中转` 这种才按国内算。

系统代理模式只转发 TCP，游戏联机走的是 UDP：所以按区服加速后，加速页会提示联机对局要切到 TUN 模式，否则这一局等于没加速。

## 目录

```
core/                mihomo 内核、wintun 驱动与内置 GeoIP 库（gitignore）
data/                运行时配置、节点缓存、日志、运行期 GeoIP 库（gitignore）
public/index.html    游戏库主页
public/settings.html 设置页（节点控制台）
public/home.js       主页交互
public/app.js        设置页交互
shared/              两端共用的游戏库与 API 模块（唯一源）
shared/server-regions.js  区服表、节点出口区域识别、区服选路方案
scripts/sync-shared.mjs      把 shared/ 同步到手机端 assets
scripts/preview-server.mjs   假数据预览服务（只用来调界面/截图）
scripts/capture.ps1          Edge 无头截图
shared/games-catalog.json  两端共用的游戏清单（生成物）
scripts/build-catalog.mjs  清单生成（种子 + Steam 热销榜 + 封面缩略图）
scripts/catalog/           清单种子与抓取/缩图脚本
src/games.js         清单加载、路径探测、进程名回退、启动
src/local-games.js   本机 Steam 库扫描（appmanifest + common 目录）
src/steam.js         Steam 路径识别、appid 解析、Steam 启动
src/protocols.js     节点 URI 解析
src/subscription.js  订阅下载与格式识别
src/config.js        mihomo 配置生成（按游戏进程/域名分流）
src/core.js          内核下载/启动/停止、API 封装
src/latency.js       TCP 探测、代理延迟、自动选路
src/app.js           应用状态机
src/server.js        REST API + 静态文件
android/             Android 客户端（Kotlin + VpnService + mihomo 内核）
test/                单元测试
```

## GeoIP 库（随包内置）

规则代理按「国内域名清单 + `GEOIP,CN,DIRECT`」分流，后者要一份 MMDB 才能用。这份库现在随安装包
内置，不再指望首次启动时现场下载（国内网络下 GitHub / jsdelivr 经常连不上，而缺库时内核会为这条
规则自己去下 mmdb，然后卡到启动超时）：

- 打包：`npm run fetch-geoip`（Windows 用，落到 `core/geoip.metadb`）、`npm run fetch-geoip -- --android`
  （手机端用，落到 `android/app/src/main/assets/geoip.metadb`）；`npm run fetch-core` 会顺带取 Windows 那份。
- 运行时：电脑端启动时把 `core/geoip.metadb` 复制进 `%APPDATA%\xf-accelerator\data`（数据目录里已有
  合法库、且不比它旧就跳过）；手机端把 APK assets 里那份复制进 `filesDir/mihomo/`，App 更新过才重抄。
- 校验口径两端一致：体积 ≥1MB 且尾部 512 字节含 `MaxMind.com`；不合法就不落盘，规则退回只用域名清单。
- 数据来源：MetaCubeX/meta-rules-dat 的 `geoip.metadb`（由 MaxMind GeoLite2 数据生成）。

## REST API

| 方法 | 路径 | 说明 |
| --- | --- | --- |
| GET | `/api/status` | 完整状态（节点、选中节点、测速进度、内核、日志） |
| GET | `/api/games` | 内置清单 + 本机扫描到的游戏（含安装路径与 appid） |
| GET | `/api/games/regions?id=genshin` | 该游戏的区服列表：每服的加速方案（node/fallback/direct）与区内线路数 |
| POST | `/api/games/detect` | `{ "id": "cs2" }` 自动检测路径 |
| POST | `/api/games/path` | `{ "id": "cs2", "path": "..." }` 保存路径 |
| POST | `/api/games/browse` | 打开 Windows 文件选择框 |
| POST | `/api/games/launch` | `{ "id": "cs2" }` 启动游戏；Steam 游戏走 Steam 客户端启动 |
| POST | `/api/subscription` | `{ "url": "..." }` 导入订阅 |
| POST | `/api/test` | `{ "samples": 3 }` 全部测速 |
| POST | `/api/connect` | `{ "mode": "tun", "gameId": "genshin", "region": "asia", "node": "..." }`；`region` 决定候选节点与分流域名，不传就用上次选过的区服 |
| POST | `/api/select` | `{ "node": "..." }` 手动选节点，空字符串恢复自动 |
| POST | `/api/disconnect` | 断开并恢复系统代理 |
| GET | `/api/config` | 查看生成的 mihomo 配置（脱敏） |

## 界面预览与截图

预览服务只用假数据，不启动 mihomo 内核，适合调样式和出对照截图。

    node scripts/preview-server.mjs --run --mode android --port 5181
    node scripts/preview-server.mjs --run --mode desktop --port 5182
    powershell -ExecutionPolicy Bypass -File scripts/capture.ps1 -Url "http://127.0.0.1:5181/frame?w=390&h=900&src=/%3Ftab%3Dgames" -Out shots/android.png

## 测试

```
npm test
```

目前 247 项：协议解析、订阅格式、机场信息条目过滤、游戏目录与本机扫描、清单生成结果、按 appid 识别与进程名回退、配置分流、全局代理与国内直连、Steam appid、测速回填与补测、自动选路迟滞与换线冷却、游戏中保持线路、测速降频调度、区服识别与区内选路（含国服直连拦截）、手机端区服表副本与判定一致性、两端共用的筛选与未安装态。

## 安全说明

- 控制台只监听 `127.0.0.1`，不对局域网开放。
- 订阅链接、节点凭据、游戏路径保存在 `data/settings.json` 和 `data/nodes.json`，不要提交到仓库（已在 `.gitignore`）。
- mihomo 控制端口使用每次启动随机生成的 secret。
- TUN 模式需要管理员权限；请只使用自己信任的订阅。

## 已知限制

- 列表只显示已安装的游戏；清单覆盖不到的新游戏，靠本机扫描（Steam/安装目录/手机已装应用）或手动指定 exe 仍能加速。
- 区服表覆盖清单里的约 100 款游戏；清单外的本机游戏（`pkg:<包名>`）没有区服选择，按原来的自动测速选最快。
- 极少数拿不到任何图标的游戏会显示首字母色块。
- 启动后会自动测速全部节点（约 10–15 秒），期间主页按钮暂时禁用。
- TUN 模式需要管理员权限；普通权限下会提示使用 `start-admin.bat`。
- 节点是否可用取决于机场本身；连续超时的节点会被标记为不可用并跳过。
- TUN 端到端连接尚未在无管理员环境下验证；配置和游戏分流规则已通过 `mihomo -t` 校验。