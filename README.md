# XF Accelerator

基于 **mihomo（Clash.Meta）内核** 的节点游戏加速器。主页是类似 UU 的游戏库：选择游戏、一键加速、自动找路径、直接启动；设置页负责订阅、节点测速和自动选路。

## 三个页面

- **主页 `/`**：游戏库。搜索/分类浏览游戏，选中后开始加速或启动游戏。
- **代理 `/proxy`**：VPN 式大圆圈。点击圆圈连接全局代理，再点一次断开。
- **设置 `/settings`**：节点控制台。订阅导入、节点测速、自动选路、模式切换、本地端口、内核与日志。

## 功能

- **启动即可用**：打开控制台后自动测速全部节点，选中当前网络下延迟最低的节点
- **19 款首批游戏**：Steam 平台、超级大动物逃杀、街霸6、英雄联盟、无畏契约、原神、崩坏：星穹铁道、绝区零、CS2、DOTA2、PUBG、APEX、永劫无间、三角洲行动、守望先锋、彩虹六号、幻兽帕鲁、命运 2、星际战甲
- **官方图标**：Steam 库官方封面、Steam 官方标志，以及 Riot / 米哈游官方图标；游戏卡片不再使用文字占位
- **自动找路径**：Steam 库、注册表、常见安装目录自动探测；找不到时弹窗选择 exe，路径保存到本机
- **只加速选中的游戏**：按游戏进程（如 `cs2.exe`）分流，Steam 平台额外按域名分流，其他流量直连
- **TUN / 系统代理双模**：TUN 需要管理员权限；系统代理适合商店、社区和下载
- **本地端口可编辑**：设置页可修改 1024–65535 的本地代理端口，保存后自动重启内核
- **全协议节点**：Hysteria2、VLESS（WS / gRPC / Reality）、VMess、Trojan、Shadowsocks、SSR、TUIC、SOCKS5
- **两种订阅格式**：Base64 节点列表、Clash YAML
- **自动选路**：周期性测速 + 迟滞防抖（默认领先 20ms 且连续 2 轮才切换）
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

生成 `dist/XF-Accelerator-Setup-0.3.0.exe`。安装包内置 mihomo 内核，启动时自动检查 GitHub Releases；有新版本时弹窗展示 release notes，点「下载应用」后自动安装并重启，更新完成后再展示一次介绍。检测和下载更新时，如果全局代理已连接，会走本机 7890 端口。

## 游戏列表

首批游戏清单在 `src/games.js` 的 `GAMES` 数组里，新增游戏只需要加一个条目（名称、进程名、exe 名、Steam 文件夹或常见路径）。Steam 平台本身作为"Steam 平台"条目，加速的是 Steam 客户端，不是单个游戏。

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
                     AutoSelector（阈值 + 连续确认）
                           ▼
                    GAME 组切换到最优节点
```

**为什么不能只 ping 节点 IP**：同一机场的多个 VLESS 节点常常共用同一个 CDN 入口域名和 IP，只有 SNI/Host 不同。ping 这个 IP 对所有节点结果一样，区分不出线路好坏；只有"通过节点实际发一次请求"才能测到入口 + 出口的完整链路。

## 目录

```
core/                mihomo 内核与 wintun 驱动（gitignore）
data/                运行时配置、节点缓存、日志、GeoIP（gitignore）
public/index.html    游戏库主页
public/settings.html 设置页（节点控制台）
public/home.js       主页交互
public/app.js        设置页交互
src/games.js         游戏清单、路径探测、启动
src/steam.js         Steam 路径识别
src/protocols.js     节点 URI 解析
src/subscription.js  订阅下载与格式识别
src/config.js        mihomo 配置生成（按游戏进程/域名分流）
src/core.js          内核下载/启动/停止、API 封装
src/latency.js       TCP 探测、代理延迟、自动选路
src/app.js           应用状态机
src/server.js        REST API + 静态文件
test/                单元测试
```

## REST API

| 方法 | 路径 | 说明 |
| --- | --- | --- |
| GET | `/api/status` | 完整状态（节点、选中节点、内核、日志） |
| GET | `/api/games` | 游戏库和安装路径 |
| POST | `/api/games/detect` | `{ "id": "cs2" }` 自动检测路径 |
| POST | `/api/games/path` | `{ "id": "cs2", "path": "..." }` 保存路径 |
| POST | `/api/games/browse` | 打开 Windows 文件选择框 |
| POST | `/api/games/launch` | `{ "id": "cs2" }` 启动游戏 |
| POST | `/api/subscription` | `{ "url": "..." }` 导入订阅 |
| POST | `/api/test` | `{ "samples": 3 }` 全部测速 |
| POST | `/api/connect` | `{ "mode": "tun", "gameId": "cs2", "node": "..." }` |
| POST | `/api/select` | `{ "node": "..." }` 手动选节点，空字符串恢复自动 |
| POST | `/api/disconnect` | 断开并恢复系统代理 |
| GET | `/api/config` | 查看生成的 mihomo 配置（脱敏） |

## 测试

```
npm test
```

目前 29 项：协议解析、订阅格式、游戏目录、配置分流、全局代理、Steam 路径、自动选路迟滞。

## 安全说明

- 控制台只监听 `127.0.0.1`，不对局域网开放。
- 订阅链接、节点凭据、游戏路径保存在 `data/settings.json` 和 `data/nodes.json`，不要提交到仓库（已在 `.gitignore`）。
- mihomo 控制端口使用每次启动随机生成的 secret。
- TUN 模式需要管理员权限；请只使用自己信任的订阅。

## 已知限制

- 首批游戏清单是 19 款；更多游戏在 `src/games.js` 里按同样结构扩展。
- 启动后会自动测速全部节点（约 10–15 秒），期间主页按钮暂时禁用。
- TUN 模式需要管理员权限；普通权限下会提示使用 `start-admin.bat`。
- 节点是否可用取决于机场本身；连续超时的节点会被标记为不可用并跳过。
- TUN 端到端连接尚未在无管理员环境下验证；配置和游戏分流规则已通过 `mihomo -t` 校验。
