<!-- deep-ptc:project-cards v1 next=R1,F47,Q1,T13 -->
# Project cards

> Maintained by Deep PTC in DeepSeek Harness: edit in a Deep PTC conversation, view 特点卡片 / Project cards.
> User-approved settings guide this project. Features and requirements are records that can be checked and corrected.

## 功能记录
<!-- card id=features kind=features rev=27 updated=2026-12-03T16:03:35.690Z -->

- **F1** 手机控制中心磁贴（MihomoTileService）：点一下开/关加速，不打开 App；状态 ACTIVE/INACTIVE + 副标题；首次未授权时拉起 App 自动连接；长按经 QS_TILE_PREFERENCES 直接进 App。真机（Android 17）已验证点击开关与长按。
- **F2** 加速范围由入口决定（手机端+电脑端）：代理页/控制中心磁贴=全局代理，游戏页=只加速选中游戏；电脑端游戏分流以 MATCH,DIRECT 收尾，手机端按 addAllowedApplication 收包名。已删除「加速范围」开关与 accelScope 字段。真机验证：全局连接放行全部 uid，游戏连接只放行目标游戏 uid。
- **F3** 修复：全局代理连接时游戏页误显示某游戏「正在加速」——判断改为 scope=game 且该游戏在加速列表里；全局时显示中性文案，点「立即加速」会切换为游戏模式。
- **F4** 游戏列表与加速页按 biubiu 实拍改造为白色主题，两端各用一套布局不混用：电脑端游戏库是「左侧竖排游戏栏 + 右侧大图舞台 + 居中开始加速胶囊」；手机端是「搜索 + 分类胶囊 + 竖排大卡片」。加速页手机端为全屏竖排（顶栏游戏名、引擎/网络/延迟/出口节点、带标注的走势图、底部停止/打开）；电脑端为铺满窗口的三段式（顶栏、左连接信息与节点、右大数字与走势图、底部操作），不使用弹窗卡片与模糊底图。
- **F5** 游戏库逻辑收敛到 shared/：game-library.js（筛选、分类、选中回退、加速态判定、卡片与列表刻画、时长/丢包/走势格式化）与 api-client.js；电脑端由 src/server.js 挂载 /shared/，手机端用 npm run sync-shared 复制到 assets/www/shared，npm test 有一条测试防止副本漂移。
- **F6** 修复 5 处问题：电脑端加速页与悬浮条显示选中游戏而非正在加速的游戏；电脑端每次轮询重建左栏；手机端「刷新」清错缓存字段导致列表不重建；手机端遗留复选框逻辑会清空加速列表；注册表探测依赖不存在的 keywords 字段从未生效（改为用游戏名与 pathHints 目录名兜底）。
- **F7** 界面验证工具：scripts/preview-server.mjs 提供假数据预览（/frame 固定视口、scenario 切换加速态、click 自动点选，并记录写请求与 warming 场景），scripts/capture.ps1 用本机 Edge 无头截图；真机参照与验收图在 .probe/phone/ 与 shots/。
- **F8** 出口节点与节点选择统一：自动选择模式下「出口节点/当前节点」显示实际在用的节点名（shared 的 exitNodeName：锁定节点 → 实测最低延迟 → 才回退「自动选择」）；两端节点选择收敛为同一套节点行（shared 的 pickListHtml），电脑端居中弹窗、手机端底部抽屉与节点页共用同一份 HTML，删掉原生下拉框、手机端「自动选择最低延迟」复选框与节点页独立开关；手动选节点即锁定（电脑端后端补 pinnedNode，自动选路只在 autoSelect 且未锁定时执行，设置里重开自动选择即解锁）。节点名过长时两端都改两行显示，手机端选完节点抽屉自动收起。顺带修复加速页 accelNetwork/accelUptime 重复 id 导致「已加速」不刷新。验证：单元测试 62 项通过；预览截图（电脑 1440×900 / 手机 390×844）覆盖自动与锁定两向；真机（小米 23049RAD8C）加速后出口节点显示实际线路、抽屉与电脑端弹窗同一套行样式。
- **F9** 电脑端打开即可加速：启动预热（逐个测速全部节点）期间不再禁用游戏页「开始加速/开始游戏」与代理页连接按钮，点了立刻建连；预热或后台测速被人为连接打断时丢弃过期结果，不再把所有节点延迟刷成 --。验证：.probe/verify-desktop-warming.mjs（warming 场景按钮可用且发出 /api/connect）。
- **F10** 「开始游戏/打开游戏」一步加速：未加速时先按该游戏建连（游戏分流，同时带起本地代理）再启动游戏；已加速则只启动、不改当前范围（F2/F3）；无订阅或 TUN 无权限时提示原因并仍启动游戏。验证：.probe/verify-desktop-launch.mjs（未加速 connect→launch；已加速只 launch，gameId=cs2、范围 game）。
- **F11** 手机端后台自动选路：连接成功即启动周期测速循环（磁贴/服务拉起的连接也生效）；界面切到后台且已连接时不再停循环，只在未连接或后台断开时停。验证：真机小米 23049RAD8C（178 节点）切后台后 86 秒完成一轮测速（测速完成 31/178）并自动选路。
- **F12** 手机端通知栏/磁贴节点实时更新：自动选路或手动换节点即刷新前台服务通知「范围 · 节点名」，并广播 ACTION_NODE 让磁贴副标题同步；文本未变不重复通知。验证：真机通知从「全局加速 · 自动选择」更新为自动选中的「全局加速 · 🇯🇵 VLESS-优选-shlii-日本大流量落地」；release 包已重新构建并安装。
- **F13** 电脑端测速未完成也能选节点：顶栏节点按钮与代理页节点按钮不再因启动预热（warming）禁用，打开程序后可立刻换线路；手动选节点仍锁定、选「自动选择」解锁，加速页与顶栏同步显示新线路。验证：.probe/verify-desktop-node-picker.mjs（正常选择、加速页切换、自动选择解锁、预热中换节点、代理页弹窗五项通过）。
- **F14** F14 本机游戏库：扫描所有 Steam 库的 appmanifest_*.acf 与 steamapps/common，把本机下载了但不在内置清单里的游戏并入 /api/games；按用户要求左栏仍是单一的「我的游戏」列表（不做我的游戏/游戏库切换），只显示已安装/已下载的游戏。验证：真实 /api/games 19 款、已安装 3 款（Steam、超级动物大逃杀 appid 843380、街霸6 appid 1364780）；预览截图 shots/new-desktop-home.png。
- **F15** F15 Steam 游戏经 Steam 启动：解析 appmanifest 得到 appid，用 steam://rungameid/<appid> 经 shell 拉起 Steam 由 Steam 启动游戏，不再直接 spawn exe（避免以管理员跑 TUN 时游戏继承管理员权限、Steamworks 连不上普通权限的 Steam 客户端）。验证：/api/games/launch 返回 via=steam；Steam 控制台日志 ExecCommandLine steam.exe -- steam://rungameid/843380；游戏进程父进程为 steam.exe。TUN 加速下的游戏内表现待用户确认。
- **F16** F16 测速修复：并发 4→12（手机 16）、结果逐条回填、失败节点补测一次、状态带测速进度与「不可用」标记；AUTO 组从 url-test 改为 select，内核不再自行全量体检，连接时选具体线路不选 AUTO。验证：真实 178 节点手动全量测速 25.0s、178/178 全部测到、128 可用、进度 0→178 逐条增长；单测覆盖回填与补测。
- **F17** F17 网络卡顿与下载：全量测速从每 60 秒一轮改为每 5 分钟一轮（游戏进行中只探当前线路），去掉每轮 178 个 TCP 入口握手，find-process-mode 改 strict；全局代理默认国内直连（GEOIP,CN + Steam 下载 CDN 直连），设置页可关闭。验证：调度单测、配置单测、真实测速 25s/178；未做长时间吞吐浸泡。
- **F18** F18 手机端同步：AUTO 组改 select、并发 16、失败补测、测速进度与不可用标记、全量测速降频；APK 编译通过（assembleRelease BUILD SUCCESSFUL）。真机验证待用户安装后确认。
- **F19** Google Play 下载慢：全局 VPN 下 Google 会把 Play 下载 302 到国内缓存 gvt1-cn.com（203.208.32.0/19），旧配置把这段流量塞进境外节点，节点侧连不上国内缓存（实测 19 秒超时），商店页面资源也会被同样拖慢。手机端 MihomoConfig 增加 IP-CIDR,203.208.32.0/19,DIRECT，让 Google 国内缓存直连手机网络；其余流量与加速范围不变。验证：真机小米 23049RAD8C + 香港节点 + 全局加速，Play 商店页面正常加载，Google Keep 12.6MB 下载 2.46MB/s 并安装成功（测完已卸载）；游戏页仍是「仅加速 1 个游戏（绝区零）」，全局页仍是全局。
- **F20** 网络类型由后端给真实链路类型：电脑端 src/network.js 后台每 20 秒用 Get-NetRoute/Get-NetAdapter 取默认路由所在物理网卡（802.11→Wi-Fi、802.3→有线网络、Wireless WAN→移动网络；排除 TUN/TAP/虚拟机；PowerShell 不可用时按网卡名兜底），手机端 NetworkState.kt 用 ConnectivityManager 遍历网络、跳过 VPN 网络并按 validated 优先取真实链路；shared 的 networkLabel 只认 type，不再把 effectiveType（4G）当网络类型，状态字段 network。验证：本机识别为 ethernet（Realtek GbE），.probe/verify-desktop-status.mjs 6 项、.probe/verify-network-uptime.mjs 15 项（有线/Wi-Fi/移动网络三种文案），真机 23049RAD8C 蜂窝下显示「移动网络」。
- **F21** 已加速时长按连接时刻计时：电脑端 src/app.js 在 connect 成功写 connectedAt、断开清空并由 status 返回 connectedSince；手机端 AppController 原生记录 connectedAt 并在 status 返回；界面用 shared 的 accelUptime 每秒重算（两端各 1 秒定时器），不再跟随 2/2.5 秒轮询跳格，断开归零、重连重新计时、重开页面/窗口不清零。验证：.probe/verify-network-uptime.mjs（227s 起算、3 秒 +3、重开页面仍 300s、断开 00:00:00、重连 ≤5s）；真机重开 Activity 后显示 00:00:31 与原生 elapsed 30.56s 一致，断开后 connectedSince=0。
- **F22** F22 游戏库覆盖主流加速器：内置清单从手写 19 款改为 shared/games-catalog.json 单一源，npm run build:catalog 由种子 121 款（国内网游/平台/手游）+ Steam 热销榜 447 款生成 568 款电脑端清单与 38 款手游清单，封面抓官方商店图（含 appdetails header_image 与 coverUrl 通道）缩到 230px，共 513 张存 public/game-covers；列表只显示本机已安装/已下载的游戏，Steam 游戏按 appid 认安装、识别到的 exe 自动补进程名，识别不到仍可手动选 exe；图标优先级：官方封面 → 旧版官方图标 → exe 自带图标（src/game-icon.js 现取）→ 首字母色块；手机端清单进 assets/www/catalog.json，按包名或应用名匹配已装应用、清单外已装游戏以 pkg:<包名> 进列表，未安装条目不参与点击/建连。验证：91 项单测；真实 /api/games 568 款 4 已安装，已安装 4 款分别取到 steam 图标与鸣潮/街霸6/超级动物大逃杀官方封面；独立数据实例截图确认左栏只有 4 款；真机 80304ad1 游戏页只显示 5 款已安装（含绝区零/鸣潮真实图标与 3 款本机游戏），分类胶囊按已安装统计。另修复安装包 files 漏 shared/**、封面 MIME、手机端清单副本漂移测试。
- **F23** F23 连接自愈（两端）：电脑端连接后每 10 秒心跳（内核接口 + 当前线路），连续 3 次失败自动重建；内核退出即自动重启（十分钟内限 5 次）；线路失效先切已测可用节点、再救援测速 10 个节点，最后才整体重建，并记住失效节点优先避开；connect 失败自动重试一次；网络指纹（类型+网卡+IPv4）变化与休眠唤醒（定时器跳 >60s）后立即校验；状态返回 recovering，界面显示「正在自动恢复」。手机端 AppController 同样 10 秒心跳（内核存活+tun2socks 存活+当前线路），复用同一 TUN fd 重启内核与隧道自愈，ConnectivityManager 网络变化后延迟 1.5 秒校验。验证：.probe/verify-stability.mjs 真实杀内核 10 项全过；111 项单测；真机 23049RAD8C 切 Wi-Fi/蜂窝 connectedSince 不变且日志出现「网络已切换，正在校验连接」。
- **F24** F24 游戏进程识别（电脑端）：新增 src/processes.js 一次取全表进程快照（PowerShell Get-Process，tasklist 兜底，2 秒缓存）替代逐个 tasklist；分流规则在 PROCESS-NAME 之外按游戏安装目录生成 PROCESS-PATH-WILDCARD，启动器换名拉起也能命中（用真实内核 mihomo -t 校验规则合法）；games.js 的 profile 带上 dirs，「游戏是否在运行」按 exe 名或安装路径判定。验证：111 项单测（目录匹配、换名拉起、宽泛目录拦截、去重）；.probe/verify-process-recognition.mjs 用真实进程 4 项全过。
- **F25** F25 手机端游戏识别与磁贴提示：GameScanner 除包名关键词与 CATEGORY_GAME 外，再用游戏库名称/别名精确匹配已装应用，并排除「游戏服务/游戏高能/米游社/库街区/SDK/service」这类系统与社区应用（系统应用只有命中游戏库才保留）——真机识别从 10 条混入 4 条商店应用收敛为 6 款纯游戏（绝区零、鸣潮×2、异环、Limbus Company、逃跑吧！少年）。MihomoTileService 点击磁贴立即 Toast「正在启动加速服务…」/「正在停止加速服务…」/「正在连接，请稍候…」，并按结果提示「加速已开启」「已停止加速」「连接失败：原因」。验证：真机截图分别抓到启动与停止提示；连接后 tun0 建立、通知栏显示「全局加速 · 香港节点」。
- **F26** F26 启动与加载提速：游戏库扫描（注册表/全盘目录/exe 图标）移到 worker 线程，冷启动不再阻塞事件循环——扫描期间 /api/status 从 1168ms 降到 8ms；/api/games 只回已安装游戏，首屏 928ms/172KB → 86ms/1.2KB；exe 图标按「路径+修改时间」落盘缓存；静态资源加 ETag/304（页面外壳仍 no-store）。顺带修复 Steam 库路径大小写重复导致同一游戏出现两次、清单外本机游戏与清单条目按 appid/目录重复。验证：117 项单测（新增 6 项回归）、真实后端接口计时、桌面截图 3 款已安装无重复。
- **F27** F27 代码结构拆分：app.js 1186 → 953 行；游戏库与 Steam 启动拆到 src/app-games.js，连接自愈（心跳/换线/救援/重建/内核退出/切网）拆到 src/app-recovery.js，数据目录与 JSON 读写拆到 src/app-store.js，方法以 Object.assign 挂回原型，调用方式不变。验证：117 项单测全绿、原型方法齐全性检查、真实接口与界面截图无回归。
- **F28** F28 稳定性和资源占用收尾：首页轮询改走 /api/status?compact=1，只回「当前选中 + 已测出延迟」的节点并附 nodeCount，178 节点下每次状态从 26.9KB 降到 1.6KB（省 94%），p95 延迟 2ms；app.log 与 core.log 按 8MB 轮转只留一份 .1 归档（原先 core.log 已 2.2MB 且只增不减）；同一条连接内改设置/换节点不再重复排 2.5 秒首轮探测（按连接维度记 probedOnce，新连接才重置）。验证：124 项单测全绿、代码规范检查通过、真实 178 节点接口计时。
- **F29** F29 首屏加载态与失败重试：首页首屏加载时左栏渲染骨架占位（4 个 shimmer 条，遵守 prefers-reduced-motion），不再先空着再突然跳出列表；连不上本地后端时禁止空态显示「无法连接本地服务：原因」并支持点击重试，不必重启程序。验证：6 项浏览器断言全过、真实后端截图界面无回归、124 项单测全绿。
- **F30** F30 跨平台路径修复：path.basename 在 Linux 只认「/」，Windows 路径（D:\Games\Foo\FooGame.exe）会原样返回，导致 Linux CI 上「识别到的 exe 补进程名」断言失败、Android 打包任务挂掉。新增 src/path-utils.js 的 baseNameOf（按 / 与 \ 双分隔符切分），games.js / steam.js / app.js / local-games.js 中处理 Windows 路径处统一改用它。验证：127 项单测全绿；把 path.basename 模拟成 Linux 语义后 games 测试 10 项全过。
- **F31** F31 系统托盘快捷菜单：electron/tray.mjs，点窗口 × 收进托盘继续加速（不再直接退出），托盘菜单显示「全局/游戏加速 · 节点」，已连接时多一项「断开加速」，左键单击直接打开主界面，右键菜单；状态每 4 秒轮询且文本未变不重建菜单。托盘建不起来（图标损坏/平台无托盘）自动退回原有的关窗口退出行为。菜单逻辑抽成纯函数 trayLabel/trayMenuModel/menuTemplate，6 项单测覆盖未连接/已连接/断开项/回车回调。
- **F32** F32 开机自启动开关：electron/autostart.mjs + electron/preload.cjs，设置页「03 桌面行为」面板提供开关，走 setLoginItemSettings 真实写入系统（macOS 加 openAsHidden），状态以系统为准回读；未打包或浏览器打开时置灰并说明原因；开机自启拉起的那次启动先进托盘不抢焦点。
- **F33** F33 累计加速时长：src/usage.js，连接时记开始时刻并落盘、断开/自愈重建/退出时结算累加，进程被杀的残留段下次启动补账，单段 24 小时封顶防时钟跳变；status 返回 usage{totalMs,sessions,lastAt}，两端加速页显示「累计加速」（已结算 + 本次连接，每秒刷新）。7 项单测覆盖清零/累加/补账/封顶/时钟回拨/坏文件。
- **F34** F34 Electron 子模块导入修正：具名导出（app/Tray/Menu/nativeImage）只有应用入口能静态 import，被入口导入的子模块必须 createRequire 加载，否则解析到 npm shim 并在启动时崩溃。tray.mjs 与 autostart.mjs 已按此修正；新增 XF_SELFCHECK_FILE 自检入口供可运行环境复核托盘与自启能力。
- **F35** 修复首页节点弹窗信息缺失：首页轮询走 compact=1，节点只剩 name+latency，type/server/tested 全丢，弹窗里类型与地址为空、测过但不可用的节点显示 --。改为打开弹窗时拉一次完整 /api/status（失败要提示），并在测试里固定「弹窗必须用完整状态」。验证：真实 178 节点后端，修复前渲染为「赔钱机场 · 高速专线-hy256 ms」，修复后为「…HYSTERIA2 · 67.159.48.147 | 56 ms」。
- **F36** 修复紧凑状态没真正紧凑：compactNodes 把整个测速对象（name/type/server/port/samples/min/max/jitter/score/errors）塞进每个节点，178 节点全测过时每次轮询 30KB。改为只留 avg/loss，平均每节点 107B；新增回归测试断言模块体积。
- **F37** 修复加速页盖住节点弹窗与 toast：.accel-screen z-index 90 高于 modal 50 / toast 60，加速中点「切换节点」弹窗渲染在被遮住，看起来像按钮失灵。modal 提到 120、toast 移到 130。验证：CDP 在加速场景点开弹窗，elementFromPoint 命中 .pick-row（修复前命中加速页）。
- **F38** 修复 style.css 里 .pick-progress 没有闭合：它把后面 4 条规则（.rail-icon.letter、未安装置灰等）吞成了嵌套块，导致无官方封面的游戏左栏不显示彩色首字母色块、未安装置灰失效。补齐声明后括号数 510/510 平衡。
- **F39** 修复托盘退出残留后端：before-quit 里 quitting 分支直接 return 不杀后端，托盘「退出」后 mihomo、TUN、系统代理全部残留。改为无论从哪条路径退出都走后端收尾；并把 taskkill /F 换成先 POST /api/shutdown 结算时长、还原系统代理再兜底强杀（旧行为会让累计时长把「上次连接→本次启动」整段补进去）。验证：/api/shutdown 返回 200、进程退出、端口释放。
- **F40** 修复放弃自愈时不清系统代理：恢复次数超限与内核反复退出两条路径只改内存状态，注册表仍指向已无人监听的端口，用户「已断开但所有网站打不开」。两条路径统一调用 releaseSystemProxy，并补 2 项单测。
- **F41** 修复两处记账与日志缺陷：改设置触发重连前没有 settleUsage，这一段时间永久不计入累计时长（补单测）；core.log 同时被 logStream 与 appendWithRotation 写两遍导致体积翻倍、8MB 轮转阈值实际只剩 4MB，改为单一写入器并移除无用的 logStream。
- **F42** 修复连接时会误杀用户的其它 Mihomo/Clash：reapStaleCores 按镜像名 tasklist 匹配所有 mihomo.exe。改为 ownCorePids 按可执行路径只认本程序内核（CIM 优先、Get-Process 兜底，取不到路径就不清）。验证：本机两个 mihomo 同时在跑，ownCorePids 只返回本程序的 24388，未覆盖用户的 24008。
- **F43** 手机端四处修复：① stopVpn/onDestroy 在主线程同步等 tun2socks 与内核退出（最坏 3.7 秒卡 UI），改为后台线程收尾；② 自愈线程不感知断开/重连，会把新连接隧道杀掉并清零计时，加入 connectGeneration 代际校验；③ disconnect 后 vpnTunFd 从不归零，自愈会拿已关闭 fd 重建隧道，断开时置 0；④ 已连接时导入订阅只清空 selected 不重启内核，界面显示自动选择但内核仍走旧线路，改为断开并提示重连。另修磁贴 3 秒 pending 超时导致慢连接失败不提示（用 lastAction 独立记录），以及订阅列表被请求线程遍历时的并发修改异常（快照+同步）。验证：compileDebugKotlin 与 assembleDebug 均 BUILD SUCCESSFUL，app-debug.apk 35MB。
- **F44** 修复内核退出后留下僵尸进程：NativeProcess.reap 只调一次 waitpid(WNOHANG)，刚发过 SIGTERM/SIGKILL 时子进程尚未退出，返回 0 就放弃，进程留成 Z 状态。改为返回 0 时短暂轮询直到真正回收；强杀路径补一轮等待；killOrphanCores 发 SIGTERM 后也逐个 reap。验证：真机 23049RAD8C 连续三轮连接/断开与磁贴停止，ps 均无 Z 状态进程、核心进程全部退出。
- **F45** 真机验证 0.7.1（小米 23049RAD8C）：覆盖安装保留订阅与节点；首页连接后 tun0 建立、出口 IP 142.91.109.37 与界面节点一致、通知栏前台服务正常；连续 3 轮连接/断开无残留；磁贴点击写 XFTile 日志并提示「正在启动加速服务…」，连接 scope=global 生效、出口 IP 162.141.136.70；点磁贴停止时「正在停止加速服务…」「已停止加速」两条提示均出现（lastAction 独立于 3 秒 pending 生效）。
- **F46** 版本升到 0.7.2：0.7.1 发版后在真机发现内核僵尸进程残留，修复后重新出包。


## Completed tasks / 已完成任务
<!-- card id=tasks kind=tasks rev=17 updated=2026-12-03T13:05:29.241Z -->
- **T1** [done] 修复电脑端打开程序不能直接加速的问题 — 修复电脑端打开程序不能直接加速、手机端后台不自动选路、通知栏不更新节点三项，预览与真机验证通过 (12/01)
- **T2** [done] 修复电脑端不能选择节点的 bug — 修复电脑端测速未完成（预热）时无法选择节点：节点按钮不再被 warming 禁用，游戏页/加速页/代理页均可选，锁定与解锁规则不变 (12/01)
- **T3** [done] 打包新的电脑端与手机端客户端，更新版本号并推送 release — 发布 v0.4.2：版本号升至 0.4.2，Windows 安装包与 Android APK 本地构建通过，tag 推送后 CI 构建并发布 GitHub Release（5 个产物全部上传） (12/01)
- **T4** [done] 电脑端左侧「我的游戏」正常但「游戏库」（本机已下载游戏扫描结果）不显示，需要修好本机游戏扫描/展示 — 修复本机游戏扫描、Steam 游戏启动报错、测速只测一小部分、开加速下载慢/卡顿四项；75 项单测、真实 178 节点 25s 测速、Steam 父进程验证、国内下载吞吐对照通过。 (12/01)
- **T5** [done] 通过加速器从 Google 商店（Google Play）下载应用时速度缓慢，需要定位并修好 — 修复手机全局加速下 Google Play 商店页面与下载缓慢：Google 把 Play 下载 302 到国内缓存 gvt1-cn.com 却被境外节点拖死；手机端把 203.208.32.0/19 改为直连。真机实测 Play 下载 2.46MB/s，游戏/全局范围不变；已提交 c4ec954。 (12/01)
- **T6** [done] 修复「网络类型识别错误」的 bug — 网络类型改为后端真实链路（电脑端网卡 / 手机端 ConnectivityManager），已加速时长按连接时刻每秒重算；83 项单测、浏览器 15 项断言、真机小米验证通过。 (12/01)
- **T7** [done] 适配主流加速器的全部游戏 — 内置清单扩到 568 款电脑游戏 + 38 款手游（种子 + Steam 热销榜，513 张官方封面），列表只显示本机已安装游戏；电脑端按 appid 识别并自动补进程名、图标按「封面→官方图标→exe 图标」兜底，手机端清单进 APK 并按包名/应用名匹配已装游戏、清单外游戏以 pkg: 进列表；91 项单测、真实实例截图与真机小米验证通过，APK 构建成功。 (12/01)
- **T8** [done] 打包新一版客户端：电脑端（Windows 安装包）与手机端（Android APK）都要重新构建。 — 发布 v0.5.0：版本号升至 0.5.0（两端一致），Windows 安装包与 APK 本地构建通过，tag v0.5.0 推送后 CI 发布 GitHub Release，5 个产物上传齐全 (12/01)
- **T9** [done] 提交并构建新版本：连接自愈、游戏进程识别、磁贴启动提示三项改动提交为 2d19f1d，版本升至 0.6.0，tag v0.6.0 推送后 CI 构建成功，Release 上传 5 个产物（Windows 安装包 140.65 MB、APK 30.05 MB、latest.yml、blockmap、android-latest.json）；CI 的 APK 已装到真机确认 versionName=0.6.0。本地 electron-builder 打包因 Electron 包下载为 0 字节失败，Windows 安装包由 CI 产出。
- **T10** [done] 优化连接的稳定性（电脑端与手机端加速连接） — 三项优化已提交并发布 v0.6.0，CI 构建成功、Release 产物齐全，APK 已装真机验证 (12/03)
- **T11** [done] 优化 xf-jsQ 项目：优先解决「加载慢」，再依次推进稳定性与性能、代码结构、工程交付、界面体验四个方向。 — 加载提速、代码结构拆分、CI 质量门禁与稳定性收尾全部完成：124 项单测通过，已提交 6 次并推送远端 efa31e7。 (12/03)
- **T12** [done] 发版：把上一轮优化打包成 0.6.1 并发布 GitHub Release，电脑端与手机端都出包。 — v0.6.1 已发布：首屏加载骨架与失败重试、跨平台路径修复；CI 四任务全绿，Release 五个产物齐全，127 项单测通过。 (12/03)