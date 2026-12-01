// 两端（电脑端页面 / 手机端 WebView 页面）共用的游戏库逻辑。
// 唯一源在 shared/，手机端由 scripts/sync-shared.mjs 复制到 assets/www/shared/。
// 这里只放纯函数：不读 DOM、不碰网络，方便用 node --test 直接覆盖。

const ESCAPE_MAP = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" };
const FALLBACK_ICON = "/icon.svg";

export const ALL_CATEGORIES = "全部";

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
  return [ALL_CATEGORIES, ...new Set(list.map((game) => game.category).filter(Boolean))];
}

export function filterGames(games, { query = "", category = ALL_CATEGORIES, installedOnly = true } = {}) {
  const keyword = String(query).trim().toLowerCase();
  return (games || []).filter((game) => {
    if (installedOnly && !game.installed) return false;
    if (category && category !== ALL_CATEGORIES && game.category !== category) return false;
    if (!keyword) return true;
    return [game.name, game.category, game.short].filter(Boolean).join(" ").toLowerCase().includes(keyword);
  });
}

/** 本地记住的选择如果失效（卸载/换机），回退到第一个可用游戏。 */
export function selectGame(games, storedId) {
  const list = games || [];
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

function iconTag(game, className) {
  const icon = game.icon || FALLBACK_ICON;
  return '<span class="' + className + '"><img src="' + escapeHtml(icon) + '" alt="" loading="lazy"'
    + " onerror=\"this.onerror=null;this.src='" + FALLBACK_ICON + "'\" /></span>";
}

/** 电脑端左栏：竖排图标。 */
export function railItemHtml(game, { selected = false, accelerating = false } = {}) {
  return '<button type="button" class="rail-item'
    + (selected ? " selected" : "") + (accelerating ? " accelerating" : "")
    + '" data-game="' + escapeHtml(game.id) + '" title="' + escapeHtml(game.name) + '">'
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

/** 浏览器给出的网络类型；页面上显示成 Wi-Fi / 移动网络。 */
export function networkLabel(connection) {
  if (!connection) return "";
  if (connection.type === "wifi") return "Wi-Fi";
  if (connection.type === "cellular") return "移动网络";
  return connection.effectiveType ? String(connection.effectiveType).toUpperCase() : "";
}

/** 手机端「我的游戏」：横向大卡片（游戏图做底、左侧图标与名称、右侧加速胶囊）。 */
export function rowItemHtml(game, { selected = false, accelerating = false } = {}) {
  const icon = escapeHtml(game.icon || FALLBACK_ICON);
  return '<button type="button" class="game-row'
    + (selected ? " selected" : "") + (accelerating ? " accelerating" : "") + '"'
    + ' data-game="' + escapeHtml(game.id) + '"'
    + " style=\"--art:url('" + icon + "')\">"
    + '<span class="row-icon"><img src="' + icon + '" alt="" loading="lazy"'
    + " onerror=\"this.onerror=null;this.src='" + FALLBACK_ICON + "'\" /></span>"
    + '<span class="row-info"><strong>' + escapeHtml(game.name) + "</strong>"
    + "<small>" + escapeHtml(game.category || "") + "</small></span>"
    + '<span class="row-action">' + (accelerating ? "打开游戏" : "加速") + "</span>"
    + "</button>";
}

/** 手机端栅格：图标 + 名称，加速中带角标。 */
export function gridItemHtml(game, { selected = false, accelerating = false } = {}) {
  return '<button type="button" class="game-tile'
    + (selected ? " selected" : "") + (accelerating ? " accelerating" : "")
    + '" data-game="' + escapeHtml(game.id) + '">'
    + iconTag(game, "tile-icon")
    + '<strong class="tile-name">' + escapeHtml(game.name) + "</strong>"
    + (accelerating ? '<em class="tile-badge">加速中</em>' : "")
    + "</button>";
}

export function chipHtml(category, active) {
  return '<button type="button" class="biu-chip' + (active ? " active" : "") + '" data-category="'
    + escapeHtml(category) + '">' + escapeHtml(category) + "</button>";
}

/** 两端统一的节点选择行：单选圈 + 名称/类型 + 延迟。auto=true 时是「自动选择」入口。 */
export function pickRowHtml(node, { active = false, auto = false, current = "" } = {}) {
  const name = auto ? "自动选择" : String(node?.name || "");
  const sub = auto
    ? (current ? "当前线路 " + current + " · 自动测速选优" : "实时测速，自动切最低延迟")
    : [String(node?.type || "").toUpperCase(), String(node?.server || "")].filter(Boolean).join(" · ");
  const value = node?.latency?.avg ?? null;
  // 测过但拿不到延迟 = 不可用：跟"还没测"要区分开，
  // 否则用户看到一列 "--" 会以为测速根本没测到这些节点。
  const unavailable = value == null && node?.tested === true;
  const latencyText = value == null ? (unavailable ? "不可用" : "--") : Math.round(Number(value)) + " ms";
  const tone = value == null ? (unavailable ? "bad" : "none") : latencyTone(value);
  return '<button type="button" class="pick-row' + (active ? " active" : "") + '" data-node="' + escapeHtml(auto ? "" : name) + '">'
    + '<span class="pick-radio" aria-hidden="true"></span>'
    + '<span class="pick-info"><strong>' + escapeHtml(name) + "</strong><small>" + escapeHtml(sub) + "</small></span>"
    + (auto ? "" : '<em class="pick-lat ' + tone + '">' + latencyText + "</em>")
    + "</button>";
}

/**
 * 两端共用的节点列表：「自动选择」行 + 按延迟从低到高的节点行。
 * 电脑端弹窗和手机端抽屉都只渲染这一份 HTML，选中态规则也就只有一处。
 */
export function pickListHtml(status) {
  const auto = isAutoMode(status);
  const current = exitNodeName(status);
  const rank = (node) => {
    if (node?.latency?.avg != null) return 0;
    return node?.tested ? 2 : 1;
  };
  const rows = [...(status?.nodes || [])]
    .sort((a, b) => {
      const byRank = rank(a) - rank(b);
      if (byRank !== 0) return byRank;
      const left = a.latency?.avg ?? Number.POSITIVE_INFINITY;
      const right = b.latency?.avg ?? Number.POSITIVE_INFINITY;
      return left - right;
    })
    .map((node) => pickRowHtml(node, { active: !auto && node.name === status?.selected }));
  // 「当前线路」只在自动模式下才有意义：锁定节点时那一行本身已经说明了线路。
  return pickRowHtml(null, { auto: true, active: auto, current: auto && current !== "自动选择" ? current : "" })
    + rows.join("");
}
