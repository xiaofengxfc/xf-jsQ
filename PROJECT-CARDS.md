<!-- deep-ptc:project-cards v1 next=R1,F14,Q1,T4 -->
# Project cards

> Maintained by Deep PTC in DeepSeek Harness: edit in a Deep PTC conversation, view 特点卡片 / Project cards.
> User-approved settings guide this project. Features and requirements are records that can be checked and corrected.

## 功能记录
<!-- card id=features kind=features rev=13 updated=2026-11-30T19:01:17.462Z -->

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


## Completed tasks / 已完成任务
<!-- card id=tasks kind=tasks rev=3 updated=2026-11-30T19:13:59.125Z -->

- **T1** [done] 修复电脑端打开程序不能直接加速的问题 — 修复电脑端打开程序不能直接加速、手机端后台不自动选路、通知栏不更新节点三项，预览与真机验证通过 (12/01)
- **T2** [done] 修复电脑端不能选择节点的 bug — 修复电脑端测速未完成（预热）时无法选择节点：节点按钮不再被 warming 禁用，游戏页/加速页/代理页均可选，锁定与解锁规则不变 (12/01)
- **T3** [done] 打包新的电脑端与手机端客户端，更新版本号并推送 release — 发布 v0.4.2：版本号升至 0.4.2，Windows 安装包与 Android APK 本地构建通过，tag 推送后 CI 构建并发布 GitHub Release（5 个产物全部上传） (12/01)
