// 两端（电脑端页面 / 手机端 WebView 页面）共用的游戏库逻辑。
// 唯一源在 shared/，手机端由 scripts/sync-shared.mjs 复制到 assets/www/shared/。
// 这里只放纯函数：不读 DOM、不碰网络，方便用 node --test 直接覆盖。

import { nodeInRegion, nodeRegion, nodeRegionLabel } from "./server-regions.js";

const ESCAPE_MAP = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" };
const FALLBACK_ICON = "/icon.svg";

export const ALL_CATEGORIES = "全部";
// 伪分类：只在「已安装」里挑游戏。几百款清单的默认视图靠它保持「我的游戏」的熟悉感。
export const INSTALLED_CATEGORY = "已安装";

export function escapeHtml(value) {
  return String(value ?? "").replace(/[&<>"']/g, (char) => ESCAPE_MAP[char]);
}

export function formatLatency(value) {
  return value === null || value === undefined || !Number.isFinite(Number(value))
    ? "--"
    : Math.round(Number(value)) + " ms";
}

export function latencyTone(value) {
  if (value === null || value === undefined || !Number.isFinite(Number(value))) return "none";
  if (Number(value) < 100) return "good";
  if (Number(value) < 200) return "mid";
  return "bad";
}

export function categoriesOf(games, { installedOnly = false } = {}) {
  const list = (games || []).filter((game) => !installedOnly || game.installed);
  const counts = new Map();
  for (const game of list) {
    const category = game.category || "其他";
    counts.set(category, (counts.get(category) || 0) + 1);
  }
  // 数量多的分类排前面：几百款游戏时，用户找的是 FPS/射击这些大类。
  const categories = [...counts.entries()]
    .sort((left, right) => right[1] - left[1] || String(left[0]).localeCompare(String(right[0]), "zh-CN"))
    .map(([category]) => category);
  const installed = list.filter((game) => game.installed).length;
  return installedOnly ? [ALL_CATEGORIES, ...categories] : [ALL_CATEGORIES, INSTALLED_CATEGORY, ...categories];
}

export function filterGames(games, { query = "", category = ALL_CATEGORIES, installedOnly = true } = {}) {
  const keyword = String(query).trim().toLowerCase();
  return (games || []).filter((game) => {
    if (installedOnly && !game.installed) return false;
    if (category === INSTALLED_CATEGORY) {
      if (!game.installed) return false;
    } else if (category && category !== ALL_CATEGORIES && game.category !== category) {
      return false;
    }
    if (!keyword) return true;
    // 别名也参与搜索：Steam 英文名、缩写（LOL/CF）都能搜到。
    return [game.name, game.category, game.short, ...(game.aliases || [])]
      .filter(Boolean).join(" ").toLowerCase().includes(keyword);
  });
}

/** 左栏/标题上的「已安装 X · 共 Y」。 */
export function libraryCounts(games) {
  const list = games || [];
  return { installed: list.filter((game) => game.installed).length, total: list.length };
}

/** 本地记住的选择如果失效（卸载/换机），回退到第一个可用游戏。 */
export function selectGame(games, storedId) {
  const list = games || [];
  // 列表只展示已安装的游戏，记住的选择失效（卸载/换机）就回退。
  const remembered = list.find((game) => game.id === storedId && game.installed !== false);
  if (remembered) return remembered.id;
  const firstInstalled = list.find((game) => game.installed);
  if (firstInstalled) return firstInstalled.id;
  return list[0]?.id || "";
}

export function gameById(games, id) {
  return (games || []).find((game) => game.id === id) || null;
}

/**
 * 加速范围由入口决定（F2）：电脑端用 globalProxy + activeGame，
 * 手机端用 scope + settings.gamePackages，这里统一成 "idle" | "global" | "game"。
 */
export function accelerateScope(status) {
  if (!status || !status.connected) return "idle";
  if (status.scope === "game") return "game";
  if (status.scope === "global") return "global";
  if (status.globalProxy) return "global";
  return status.activeGame?.id ? "game" : "global";
}

/** 当前正在按游戏加速的游戏 id；全局代理时一律返回 null（F3 的判定）。 */
export function acceleratingGameId(status) {
  if (accelerateScope(status) !== "game") return null;
  if (status.activeGame?.id) return status.activeGame.id;
  const picked = status.settings?.gamePackages;
  return Array.isArray(picked) && picked.length === 1 ? picked[0] : null;
}

export function isAccelerating(status, gameId) {
  return Boolean(gameId) && acceleratingGameId(status) === gameId;
}

/**
 * 「开始游戏 / 打开游戏」是否要先建连再启动（G1）：
 * 还没加速 → 先按这个游戏建连（游戏分流，同时把本地代理带起来），再启动游戏；
 * 已经在加速（游戏或全局都算）→ 只启动游戏，不改变当前加速范围（F2/F3）。
 */
export function needsAccelerateBeforeLaunch(status) {
  return !status || !status.connected;
}

export function globalConnected(status) {
  return accelerateScope(status) === "global";
}

export function nodeSignature(nodes) {
  return (nodes || []).map((node) => node.name).join("\u0001");
}

export function bestNode(nodes) {
  return (nodes || [])
    .filter((node) => node.latency && node.latency.avg !== null && node.latency.avg !== undefined)
    .sort((a, b) => a.latency.avg - b.latency.avg)[0] || null;
}

export function currentNode(status) {
  if (!status) return null;
  if (status.selected) return (status.nodes || []).find((node) => node.name === status.selected) || null;
  return bestNode(status.nodes);
}

/**
 * 自动选择模式：开了自动选路，且没有手动锁定节点。
 * 两端状态字段统一成 settings.autoSelect + settings.pinned：手机端一直这么用，
 * 电脑端补上 pinned 后两边判定才一致。
 */
export function isAutoMode(status) {
  const settings = status?.settings || {};
  return Boolean(settings.autoSelect) && !settings.pinned;
}

/**
 * 出口节点显示名：锁定或自动选中的节点名 → 实测最低延迟的节点 → 都没有才是「自动选择」。
 * 自动选择模式下也必须显示真实线路，否则用户只看到「自动选择」四个字（线上反馈过的问题）。
 */
export function exitNodeName(status) {
  const node = currentNode(status);
  if (node && node.name) return node.name;
  if (status && status.selected) return String(status.selected);
  return "自动选择";
}

function letterTile(game, className) {
  const tone = /^#[0-9a-fA-F]{3,8}$/.test(String(game.tone || "")) ? game.tone : "#5b7cfa";
  const text = String(game.short || game.name || "?").trim().slice(0, 3) || "?";
  return '<span class="' + className + ' letter" style="--tone:' + escapeHtml(tone) + '">' + escapeHtml(text) + "</span>";
}

/**
 * 图标：有封面用封面；没有封面（国内网游、没抓到图的手游）用首字母色块。
 * 不能退回统一的默认图标——几百款游戏长得一模一样就分不出来了。
 */
function iconTag(game, className) {
  if (!game.icon) return letterTile(game, className);
  return '<span class="' + className + '"><img src="' + escapeHtml(game.icon) + '" alt="" loading="lazy"'
    + " onerror=\"this.onerror=null;this.src='" + FALLBACK_ICON + "'\" /></span>";
}

/** 电脑端左栏：竖排图标。未安装的置灰但仍可选（点开提示选路径）。 */
export function railItemHtml(game, { selected = false, accelerating = false } = {}) {
  const installed = game.installed !== false;
  return '<button type="button" class="rail-item'
    + (selected ? " selected" : "") + (accelerating ? " accelerating" : "") + (installed ? "" : " uninstalled")
    + '" data-game="' + escapeHtml(game.id) + '" title="' + escapeHtml(installed ? game.name : game.name + " · 未安装") + '">'
    + iconTag(game, "rail-icon")
    + '<span class="rail-name">' + escapeHtml(game.name) + "</span>"
    + (accelerating ? '<i class="rail-live" aria-hidden="true"></i>' : "")
    + "</button>";
}

/** 加速时长：毫秒 → 00:00:23。 */
export function formatDuration(ms) {
  const total = Math.max(0, Math.floor((Number(ms) || 0) / 1000));
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const seconds = total % 60;
  const pad = (value) => String(value).padStart(2, "0");
  return pad(hours) + ":" + pad(minutes) + ":" + pad(seconds);
}

/**
 * 累计加速时长：口语化的「X 小时 Y 分钟」。
 * 单次计时用 formatDuration（时分秒），累计量按秒跳没意义，所以分开。
 */
export function formatTotalDuration(ms) {
  const minutes = Math.floor(Math.max(0, Number(ms) || 0) / 60000);
  if (minutes <= 0) return "0 分钟";
  const hours = Math.floor(minutes / 60);
  const rest = minutes % 60;
  if (!hours) return rest + " 分钟";
  return rest ? hours + " 小时 " + rest + " 分钟" : hours + " 小时";
}

/**
 * 累计时长 = 已结算总量 + 本次连接已持续的时间。
 * 界面每秒调用一次，因此这里不写盘、只做加法。
 */
export function totalAccelMs(status, now = Date.now()) {
  const settled = Number(status?.usage?.totalMs) || 0;
  const since = Number(status?.connectedSince) || 0;
  if (!status?.connected || !since || now <= since) return settled;
  return settled + (now - since);
}

/** 丢包率：0.02 → "2%"。 */
export function formatLoss(value) {
  if (value === null || value === undefined || !Number.isFinite(Number(value))) return "--";
  return Math.round(Number(value) * 100) + "%";
}

/** 延迟采样 → SVG polyline points，viewBox 默认 100×32。 */
export function sparklinePoints(values, { width = 100, height = 32, ceiling = 0 } = {}) {
  const list = (values || []).map(Number).filter((value) => Number.isFinite(value) && value >= 0);
  if (list.length < 2) return "";
  const top = ceiling > 0 ? ceiling : Math.max(...list, 1) * 1.2;
  const step = width / (list.length - 1);
  return list.map((value, index) => {
    const x = Math.round(index * step * 10) / 10;
    const y = Math.round((height - Math.min(1, value / top) * height) * 10) / 10;
    return x + "," + y;
  }).join(" ");
}

/**
 * 网络类型 → 界面文案。type 由后端给（电脑端读本机网卡，手机端读 ConnectivityManager）。
 * 浏览器 API 只做兜底：电脑端 Chromium 的 navigator.connection 没有 type 字段，
 * 只有 effectiveType（"4g" 这种是网络质量，不是网络类型），以前拿它当类型显示，
 * 电脑端接有线/宽带也一直标成「4G」。
 */
const NETWORK_LABELS = {
  wifi: "Wi-Fi", cellular: "移动网络", mobile: "移动网络",
  ethernet: "有线网络", wired: "有线网络",
  bluetooth: "蓝牙网络", wimax: "WiMAX", none: "离线", offline: "离线", vpn: "VPN",
};

export function networkLabel(info) {
  if (!info) return "";
  const type = String(info.type || "").toLowerCase();
  const label = NETWORK_LABELS[type];
  if (!label) return "";
  // 蜂窝网络带上 5G/LTE：同为移动网络时用户也想分得清。
  const subtype = String(info.subtype || "").trim().toUpperCase();
  return (type === "cellular" || type === "mobile") && subtype ? label + " · " + subtype : label;
}

/** 界面实际显示的网络文案：后端识别的真实类型优先，浏览器 API 兜底。 */
export function networkText(status, connection) {
  return networkLabel(status && status.network) || networkLabel(connection) || "未知网络";
}

/**
 * 已加速时长：以状态里的 connectedSince（连接成功那一刻）为准。
 * 断开后归零，重连从新的时刻重新算；界面每秒按它重算一次，
 * 不受 2s/2.5s 状态轮询间隔影响，重开页面或窗口也不会清零。
 */
export function accelUptime(status, now = Date.now()) {
  if (!status || !status.connected) return 0;
  const since = Number(status.connectedSince) || 0;
  if (!since) return 0;
  return Math.max(0, Number(now) - since);
}

/** 手机端「我的游戏」：横向大卡片（游戏图做底、左侧图标与名称、右侧加速胶囊）。 */
export function rowItemHtml(game, { selected = false, accelerating = false } = {}) {
  const installed = game.installed !== false;
  const art = game.icon ? " style=\"--art:url('" + escapeHtml(game.icon) + "')\"" : "";
  return '<button type="button" class="game-row'
    + (selected ? " selected" : "") + (accelerating ? " accelerating" : "") + (installed ? "" : " uninstalled") + '"'
    + ' data-game="' + escapeHtml(game.id) + '"' + art + ">"
    + iconTag(game, "row-icon")
    + '<span class="row-info"><strong>' + escapeHtml(game.name) + "</strong>"
    + "<small>" + escapeHtml(installed ? (game.category || "") : (game.category || "游戏") + " · 未安装") + "</small></span>"
    + '<span class="row-action">' + (accelerating ? "打开游戏" : installed ? "加速" : "未安装") + "</span>"
    + "</button>";
}

/** 手机端栅格：图标 + 名称，加速中带角标。 */
export function gridItemHtml(game, { selected = false, accelerating = false } = {}) {
  const installed = game.installed !== false;
  return '<button type="button" class="game-tile'
    + (selected ? " selected" : "") + (accelerating ? " accelerating" : "") + (installed ? "" : " uninstalled")
    + '" data-game="' + escapeHtml(game.id) + '">'
    + iconTag(game, "tile-icon")
    + '<strong class="tile-name">' + escapeHtml(game.name) + "</strong>"
    + (accelerating ? '<em class="tile-badge">加速中</em>' : installed ? "" : '<em class="tile-badge off">未安装</em>')
    + "</button>";
}

export function chipHtml(category, active) {
  return '<button type="button" class="biu-chip' + (active ? " active" : "") + '" data-category="'
    + escapeHtml(category) + '">' + escapeHtml(category) + "</button>";
}

/** 区服胶囊上的副标题：几条区内线路 / 直连 / 没有该区节点。 */
function regionSubText(region) {
  const nodes = Number(region?.nodes) || 0;
  if (region?.mode === "direct") return "直连";
  if (region?.mode === "fallback") return "无区内线路";
  return nodes ? nodes + " 条线路" : "";
}

/**
 * 区服胶囊：一款游戏可选的服务器区。
 * 「直连」的区服（国内服而订阅里没有国内节点）也照常显示，让用户看到"选它不会走境外节点"，
 * 而不是点了加速才发现被悄悄绕去香港。
 */
export function regionChipHtml(region, { active = false } = {}) {
  const sub = regionSubText(region);
  const direct = region.mode === "direct";
  const empty = !direct && !Number(region?.nodes);
  return '<button type="button" class="region-chip' + (active ? " active" : "")
    + (direct ? " direct" : "") + (empty ? " empty" : "") + '" data-region="' + escapeHtml(region.id)
    + '" title="' + escapeHtml(region.name + (sub ? " · " + sub : "")) + '">'
    + "<span>" + escapeHtml(region.name) + "</span>"
    + (sub ? "<em>" + escapeHtml(sub) + "</em>" : "")
    + "</button>";
}

export function regionChipsHtml(regions, { selectedId = "" } = {}) {
  return (regions || []).map((region) => regionChipHtml(region, { active: region.id === selectedId })).join("");
}

/** 加速页/状态栏上的区服文案：亚服 · 12 条线路 / 国服 · 直连。 */
export function regionSummary(status) {
  const region = status?.region;
  if (!region) return "";
  const sub = regionSubText(region);
  return sub ? region.name + " · " + sub : String(region.name || "");
}

/** 当前加速的区服是否走直连（界面据此说明"无需加速"和 UDP 提示）。 */
export function regionIsDirect(status) {
  return status?.region?.mode === "direct";
}

/**
 * 两端统一的节点选择行：单选圈 + 名称/类型 + 延迟。auto=true 时是「自动选择」入口。
 * 传了 region 时标注节点出口区域，区外节点写明「非本区」——按区服加速时它不该被当成同区线路。
 */
export function pickRowHtml(node, { active = false, auto = false, current = "", region = null } = {}) {
  const name = auto ? "自动选择" : String(node?.name || "");
  const area = auto ? "" : nodeRegionLabel(node?.region || (node ? nodeRegion(node) : ""));
  const offRegion = Boolean(node && region && !nodeInRegion(node, region));
  const sub = auto
    ? (current ? "当前线路 " + current + " · 自动测速选优" : "实时测速，自动切最低延迟")
    : [String(node?.type || "").toUpperCase(), String(node?.server || ""), area].filter(Boolean).join(" · ")
      + (offRegion ? " · 非本区" : "");
  const value = node?.latency?.avg ?? null;
  // 测过但拿不到延迟 = 不可用：跟"还没测"要区分开，
  // 否则用户看到一列 "--" 会以为测速根本没测到这些节点。
  const unavailable = value == null && node?.tested === true;
  const latencyText = value == null ? (unavailable ? "不可用" : "--") : Math.round(Number(value)) + " ms";
  const tone = value == null ? (unavailable ? "bad" : "none") : latencyTone(value);
  return '<button type="button" class="pick-row' + (active ? " active" : "") + (offRegion ? " off-region" : "")
    + '" data-node="' + escapeHtml(auto ? "" : name) + '">'
    + '<span class="pick-radio" aria-hidden="true"></span>'
    + '<span class="pick-info"><strong>' + escapeHtml(name) + "</strong><small>" + escapeHtml(sub) + "</small></span>"
    + (auto ? "" : '<em class="pick-lat ' + tone + '">' + latencyText + "</em>")
    + "</button>";
}

/**
 * 两端共用的节点列表：「自动选择」行 + 按延迟从低到高的节点行。
 * 电脑端弹窗和手机端抽屉都只渲染这一份 HTML，选中态规则也就只有一处。
 * 有区服时区内节点排前面、区外节点标注「非本区」：区服加速的意义就是别选到别的洲去。
 */
export function pickListHtml(status) {
  const auto = isAutoMode(status);
  const current = exitNodeName(status);
  const region = status?.region || null;
  const rank = (node) => {
    if (node?.latency?.avg != null) return 0;
    return node?.tested ? 2 : 1;
  };
  const regionRank = (node) => (nodeInRegion(node, region) ? 0 : 1);
  const rows = [...(status?.nodes || [])]
    .sort((a, b) => {
      const byRegion = regionRank(a) - regionRank(b);
      if (byRegion !== 0) return byRegion;
      const byRank = rank(a) - rank(b);
      if (byRank !== 0) return byRank;
      const left = a.latency?.avg ?? Number.POSITIVE_INFINITY;
      const right = b.latency?.avg ?? Number.POSITIVE_INFINITY;
      return left - right;
    })
    .map((node) => pickRowHtml(node, { active: !auto && node.name === status?.selected, region }));
  // 「当前线路」只在自动模式下才有意义：锁定节点时那一行本身已经说明了线路。
  return pickRowHtml(null, { auto: true, active: auto, current: auto && current !== "自动选择" ? current : "" })
    + rows.join("");
}