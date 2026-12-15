# 重构与游戏列表改造规划

> 历史文档：描述 0.8.8 之前的 Electron + Web 游戏加速器方案，相关功能已下线，仅作留档，不再代表当前实现。当前产品说明见仓库根目录的 README.md。

> 目标：把两端（电脑端 Electron 页面 / 手机端 WebView 页面）的游戏列表和「加速后」表现，按本机 biubiu 加速器的布局照搬，并把它的黑色主题翻译成本项目的白色主题；同时消掉两端重复逻辑、修复排查到的 bug。

## 1. 参照：本机 biubiu 加速器（v5.0.12.0，D:\tool\biubiu）

实拍结论（.probe/biubiu-full.png）：

- **电脑端是「左栏 + 主区」两栏**，不是平铺网格：
  - 左栏竖排游戏图标（约 88px 圆角方块），当前游戏用高亮描边圈出；上方是「限免福利 / 名人堂 / 我的游戏 >」分组。
  - 右主区是**当前选中游戏的大图舞台**，底部居中一颗「⚡ 立即加速」胶囊主按钮，右侧一个小圆按钮（更多/设置）。
  - 顶部：左侧 logo + 会员状态，右侧搜索框「搜索游戏」。
- **加速后**进入单独的加速页（渲染层的 `.gameBg` / `.gameInfo_left` / `.gameInfo_right`），底部固定「`.fixedGameApply`」操作条 —— 即游戏大图 + 状态 + 节点/延迟 + 操作按钮。
- **手机端以栅格列表为主**：搜索 + 分类胶囊 + 图标网格，选中后底部出现加速条，加速后进全屏加速页。

### 黑色主题 → 本项目白色主题的映射

| biubiu（暗色） | 本项目（白色） |
| --- | --- |
| `#05070d` 背景 / 深蓝渐变 | `#f4f6fa` 页面底色 + 白色卡片 |
| 白色主文字 / `#8b93a7` 次文字 | `#101828` / `#667085` |
| 青色描边高亮 `#0ef` | 项目主色 `#2563eb` 描边 + `#eaf1ff` 光晕 |
| 「⚡ 立即加速」青色胶囊 | 主色胶囊，白字，圆角 999px |
| 半透明玻璃卡片 | 白底卡片 + `0 10px 30px rgba(16,24,40,.08)` |

## 2. 改造方案

### 2.1 电脑端 `/`（public/index.html + home.js + style.css）

- 顶部工具栏：圆角搜索框（原 `#gameSearch`）+ 分类胶囊（原 `#categoryTabs`）。
- 左栏 `aside.rail`：「我的游戏」标题 + 竖排图标栏（原 `#gameGrid`），选中项主色描边、白底、外发光；图标 56–64px、圆角 18px。
- 主区 `section.stage`：选中游戏大图标 + 名称 + 分类/安装状态 + 路径（原 `#selectedPath` + 自动检测/更改）+ 模式切换（TUN / 系统代理）+ 底部居中「⚡ 开始加速」胶囊 + 「开始游戏」次按钮。
- 未导入订阅 / 权限提示保留为顶部细条，不打断两栏布局。
- 加速后：复用全屏加速页（`#accelScreen`），按白色主题重排：大图标、状态胶囊、延迟环、节点切换、结束加速/开始游戏。
- 保留的 DOM id：`#gameGrid #categoryTabs #gameSearch #gameCount #selectedIcon #selectedName #selectedMeta #selectedPath #accelerateBtn #playBtn #modeToggle #detectPathBtn #changePathBtn`，保证事件绑定与状态刷新逻辑不变。

### 2.2 手机端「游戏」页（android/.../assets/www/index.html + app.js + style.css）

以真机实拍为准（.probe/phone/biubiu-games.png、biubiu-accel.png）：

- 顶部：标题「游戏加速」+ 刷新入口（保留）。
- 搜索框 + 分类胶囊横滑。
- **竖排大卡片列表**（照 biubiu「我的游戏」）：游戏封面做卡片底图，左侧 56px 图标，中间游戏名 + 分类，右侧蓝色「加速」胶囊（加速中变「打开游戏」）。
- 去掉大块「加速范围」说明卡和底部旧加速条，卡片右侧胶囊就是加速入口。
- 加速后：全屏加速页按 biubiu 重排成白色版——顶部返回 + 游戏图标 + 名称 + 加速中胶囊，中间彩色光球，卡片里「引擎 + 网络/时长 + 实时延迟 + 出口节点 + 网络走势」，底部「停止加速 / 打开游戏」。
- 手机端拿不到丢包率（原生只上报 avg），第二个数字改为出口节点；电脑端保留丢包率。

### 2.3 两端共享

新增 `shared/`（唯一源，两端引用同一份逻辑）：

- `shared/game-library.js`：`escapeHtml`、`formatLatency`、`latencyTone`、`categoriesOf`、`filterGames`、`pickGame`、`railItemHtml`、`gridItemHtml`、`accelStateOf`（统一「加速中」判定，含 scope=game 与当前游戏匹配）。
- `shared/api-client.js`：`createApi(fetchImpl)`，统一 GET/POST 与 `{ok,error,code}` 错误处理。
- 电脑端：`src/server.js` 增加 `/shared/*` 静态挂载。
- 手机端：`scripts/sync-shared.mjs` 把 `shared/` 同步到 `android/app/src/main/assets/www/shared/`；`npm test` 增加一致性测试，防止漂移。
- 手机端 `app.js` 改为 `type="module"`，保留 `window.XFOnState` 全局回调（原生侧依赖）。

## 3. 重构范围（不做的事）

- 不动 `/api/games` 返回结构、内核配置生成、订阅解析、节点测速与选路。
- 不动 `/proxy`、`/settings` 两个页面的外观与交互（只允许复用新增的公共样式变量）。
- 不引入构建工具、框架或新依赖。

## 4. Bug 清单（已修）

| # | 现象 | 原因 | 修法 |
| --- | --- | --- | --- |
| 1 | 电脑端加速 A 游戏后再点选 B，全屏加速页和「加速中」悬浮条显示成 B | renderAccelScreen 用 state.selectedId 取游戏，没看正在加速的是谁 | 改用共享的 acceleratingGameId(status) |
| 2 | 电脑端每 2.5 秒轮询都重建左栏，悬停/点击态闪断、图标反复加载 | renderGames() 无条件重写 innerHTML | 先比内容签名，没变就跳过重建 |
| 3 | 手机端点「刷新」后列表可能不更新（增删游戏但数量没变时） | 刷新清的是 dataset.signature，列表判据却是 dataset.key | 统一用 dataset.key |
| 4 | 手机端遗留的复选框逻辑一旦被调用会清空加速列表 | toggleGame / saveGames 还在读已删除的 #gameList input[type=checkbox] | 删除死代码 |
| 5 | 注册表探测从未生效，非 Steam 安装的游戏只能靠常见路径猜 | findInRegistry 读 game.keywords，但 GAMES 里没有这个字段 | registryKeywords() 用游戏名和 pathHints 目录名兜底，并补测试 |

另外把「某个游戏是否正在加速」的判定收敛到 shared/game-library.js（accelerateScope / acceleratingGameId），避免两端各写一套、改一处漏一处。

## 5. 测试与验收

- `npm test` 全绿，新增覆盖：筛选/分类、选中项回退、加速态判定、共享资源一致性。
- 电脑端：`npm start` 后用 Playwright 截图 `/` 与加速页，与 `.probe/biubiu-full.png` 对照。
- 手机端：以 390×844 视口渲染 `assets/www` 截图，与 biubiu 手机布局对照。
- 每阶段一个 commit：规划 / 共享模块 / 手机端 / 电脑端 / 修 bug / 测试与截图。
