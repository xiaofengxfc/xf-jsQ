# XF Accelerator

基于 **mihomo（Clash.Meta）内核** 的节点游戏加速器。导入机场订阅后，自动测出每个节点的真实代理延迟，按最低延迟选路，支持 TUN 虚拟网卡接管游戏流量，也支持系统代理模式。

## 功能

- **全协议节点**：Hysteria2、VLESS（WS / gRPC / Reality）、VMess、Trojan、Shadowsocks、SSR、TUIC、SOCKS5
- **两种订阅格式**：Base64 节点列表、Clash YAML
- **真实延迟测速**：不是只 ping 节点 IP，而是通过节点实际发 HTTP 请求测端到端延迟；同时记录入口 TCP 延迟、抖动、丢包
- **自动选路**：周期性测速 + 迟滞防抖（默认领先 20ms 且连续 2 轮才切换），避免游戏中频繁跳节点
- **TUN / 系统代理双模**：TUN 接管游戏 UDP 流量；系统代理适合浏览器、下载器
- **本地控制台**：节点列表、实时延迟、测速、连接/断开、运行日志
- **崩溃恢复**：退出时自动还原系统代理，异常退出后下次启动会检测并复原

## 快速开始

要求：Windows 10/11，Node.js 20+。

1. 双击 `start.bat`（系统代理模式）或 `start-admin.bat`（TUN 模式，会弹 UAC）。
2. 浏览器打开 `http://127.0.0.1:8787`。
3. 粘贴订阅链接，点"导入节点"，会自动测速。
4. 选模式，点"连接加速"。

首次启动会自动下载：

- `core/mihomo.exe`（约 22MB）
- `data/geoip.metadb`（约 8.5MB，`GEOIP,CN,DIRECT` 规则需要）
- `core/wintun.dll`（仅 TUN 模式首次使用）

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

**关于游戏延迟**：默认测速目标是 `https://www.gstatic.com/generate_204`，代表通用网络质量。要更贴近某个游戏，可以把"测速目标"换成该游戏的登录/大厅域名（HTTP 可达的）。TUN 模式下游戏 UDP 流量会走同一个节点，但本工具不直接测 UDP RTT。

## 目录

```
core/                mihomo 内核与 wintun 驱动（gitignore）
data/                运行时配置、节点缓存、日志、GeoIP（gitignore）
public/              控制台前端（原生 HTML/CSS/JS）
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
| POST | `/api/subscription` | `{ "url": "..." }` 导入订阅 |
| POST | `/api/test` | `{ "samples": 3 }` 全部测速 |
| POST | `/api/connect` | `{ "mode": "tun" 或 "system", "node": "..." }` |
| POST | `/api/disconnect` | 断开并恢复系统代理 |
| POST | `/api/select` | `{ "node": "..." }` 手动选节点 |
| POST | `/api/settings` | 更新设置 |
| GET | `/api/config` | 查看生成的 mihomo 配置（脱敏） |

## 测试

```
npm test
```

覆盖协议解析、订阅格式、配置生成、自动选路迟滞逻辑。

## 安全说明

- 控制台只监听 `127.0.0.1`，不对局域网开放。
- 订阅链接和节点凭据保存在 `data/settings.json`、`data/nodes.json`，不要把这些文件提交到仓库（已在 `.gitignore`）。
- mihomo 的控制端口使用每次启动随机生成的 secret。
- TUN 模式需要管理员权限；请只使用自己信任的订阅。

## 已知限制

- TUN 模式需要管理员权限，普通权限下连接会提示使用 `start-admin.bat`。
- 节点是否可用取决于机场本身；连续超时的节点会被标记为不可用并跳过。
- 系统代理模式对不读取系统代理的游戏无效，这类游戏请用 TUN。
- 当前版本的 TUN 端到端连接未在无管理员环境下验证，配置生成与权限路径已验证。
