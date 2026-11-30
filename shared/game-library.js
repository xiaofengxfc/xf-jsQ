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
