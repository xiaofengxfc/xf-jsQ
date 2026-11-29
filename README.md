# XF Accelerator

基于 **mihomo（Clash.Meta）内核** 的 Steam 加速器。自动识别 Steam 安装位置，导入机场订阅后按最低延迟选路，只加速 Steam 客户端流量，支持 TUN 虚拟网卡和系统代理双模。

## 两个页面

- **主页 `/`**：Steam 加速。自动检测 Steam 路径，一键开始加速，然后直接打开 Steam。
- **设置 `/settings`**：节点控制台。订阅导入、节点测速、自动选路、模式切换、运行日志。

## 功能

- **Steam 专用分流**：按 `steam.exe` / `steamwebhelper.exe` / `steamservice.exe` 进程和 Steam 域名分流，其余流量直连
- **自动识别 Steam**：注册表、常见安装目录自动探测；找不到时弹窗选择 `steam.exe` 或安装目录
- **全协议节点**：Hysteria2、VLESS（WS / gRPC / Reality）、VMess、Trojan、Shadowsocks、SSR、TUIC、SOCKS5
- **两种订阅格式**：Base64 节点列表、Clash YAML
- **真实延迟测速**：通过节点实际发 HTTP 请求测端到端延迟，同时记录入口 TCP 延迟、抖动、丢包
- **自动选路**：周期性测速 + 迟滞防抖（默认领先 20ms 且连续 2 轮才切换）
- **TUN / 系统代理双模**：TUN 需要管理员权限；系统代理适合商店、社区和下载
- **崩溃恢复**：退出时自动还原系统代理，异常退出后下次启动会检测并复原

## 快速开始

要求：Windows 10/11，Node.js 20+。

1. 双击 `start.bat`（系统代理模式）或 `start-admin.bat`（TUN 模式，会弹 UAC）。
2. 浏览器打开 `http://127.0.0.1:8787`。
3. 首次使用先进入「设置」，粘贴订阅链接，点"导入节点"并测速。
4. 回到主页，确认 Steam 路径，点"开始加速"。
5. 加速成功后点"打开 Steam"即可。

首次启动会自动下载：

- `core/mihomo.exe`（约 22MB）
- `data/geoip.metadb`（约 8.5MB）
- `core/wintun.dll`（仅 TUN 模式首次使用）

## Steam 分流规则

Steam 加速使用独立规则集，不会把整台电脑的流量都代理走：

```
PROCESS-NAME,steam.exe,GAME
PROCESS-NAME,steamwebhelper.exe,GAME
PROCESS-NAME,steamservice.exe,GAME
DOMAIN-SUFFIX,steampowered.com,GAME
DOMAIN-SUFFIX,steamcommunity.com,GAME
DOMAIN-SUFFIX,steamstatic.com,GAME
DOMAIN-SUFFIX,steamcontent.com,GAME
DOMAIN-SUFFIX,steamserver.net,GAME
DOMAIN-SUFFIX,steamusercontent.com,GAME
...
MATCH,DIRECT
```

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
public/index.html    Steam 加速主页
public/settings.html 设置页（节点控制台）
public/home.js       主页交互
public/app.js        设置页交互
src/steam.js         Steam 路径检测、启动
src/protocols.js     节点 URI 解析 → mihomo proxy 对象
src/subscription.js  订阅下载与格式识别
src/config.js        mihomo 配置生成（TUN、DNS、规则、url-test 组）
src/core.js          内核下载/启动/停止、API 封装
src/latency.js       TCP 探测、代理延迟、统计与自动选路
src/app.js           应用状态机
src/server.js        REST API + 静态文件
test/                单元测试
```

## REST API

| 方法 | 路径 | 说明 |
| --- | --- | --- |
| GET | `/api/status` | 完整状态（内核、节点、延迟、日志） |
| GET | `/api/steam` | Steam 检测结果 |
| POST | `/api/steam/path` | `{ "path": "..." }` 设置 steam.exe 或安装目录 |
| POST | `/api/steam/browse` | 打开 Windows 文件选择框 |
| POST | `/api/steam/launch` | 打开 Steam |
| POST | `/api/subscription` | `{ "url": "..." }` 导入订阅 |
| POST | `/api/test` | `{ "samples": 3 }` 全部测速 |
| POST | `/api/connect` | `{ "mode": "tun" 或 "system", "profile": "steam" }` |
| POST | `/api/disconnect` | 断开并恢复系统代理 |
| POST | `/api/select` | `{ "node": "..." }` 手动选节点 |
| POST | `/api/settings` | 更新设置 |
| GET | `/api/config` | 查看生成的 mihomo 配置（脱敏） |

## 测试

```
npm test
```

覆盖协议解析、订阅格式、Steam 路径识别、配置生成、自动选路迟滞逻辑。

## 安全说明

- 控制台只监听 `127.0.0.1`，不对局域网开放。
- 订阅链接和节点凭据保存在 `data/settings.json`、`data/nodes.json`，不要把这些文件提交到仓库（已在 `.gitignore`）。
- mihomo 的控制端口使用每次启动随机生成的 secret。
- TUN 模式需要管理员权限；请只使用自己信任的订阅。

## 已知限制

- 当前版本先做 **Steam 客户端加速**；其他平台/游戏后续按同一套进程 + 域名分流扩展。
- TUN 模式需要管理员权限，普通权限下连接会提示使用 `start-admin.bat`。
- 节点是否可用取决于机场本身；连续超时的节点会被标记为不可用并跳过。
- 系统代理模式对部分 Steam 下载/登录流程可能不生效，优先使用 TUN。
- TUN 端到端连接尚未在无管理员环境下验证，配置生成与权限路径已验证；Steam 分流配置已通过 `mihomo -t` 校验。
