import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { spawnSync } from "node:child_process";
import { browseForExecutable, launchDetached, steamInfo, steamLibraries } from "./steam.js";
import { invalidateLocalGames, localGames, pickGameExecutable } from "./local-games.js";
import { STEAM_DOMAINS } from "./steam-domains.js";
import { exeIconDataUri } from "./game-icon.js";
import { baseNameOf } from "./path-utils.js";
import { gameRegionsFor } from "../shared/server-regions.js";

const ROOT_DIR = path.join(path.dirname(fileURLToPath(import.meta.url)), "..");
// 内置清单是 build-catalog.mjs 生成的：种子（主流网游/手游）+ Steam 热销榜。
// 几百款游戏不可能一个个写进程名，所以清单只保证「名字、分类、封面、识别线索」，
// 进程名在识别到 exe 之后自动补上（见 resolveProcesses）。
const CATALOG_PATH = path.join(ROOT_DIR, "shared", "games-catalog.json");

const FALLBACK_GAMES = [{
  id: "steam", name: "Steam 平台", short: "S", category: "平台", tone: "#1b2838", platforms: ["pc"], steam: true,
  processes: ["steam.exe", "steamwebhelper.exe", "steamservice.exe"], exeNames: ["steam.exe"], domains: STEAM_DOMAINS,
  steamAppId: null, steamFolders: [], pathHints: [], aliases: [], icon: "/game-icons/steam.png",
}];

function unique(values) {
  return [...new Set((values || []).map((item) => String(item || "").trim()).filter(Boolean))];
}

function normalizeCatalogGame(game) {
  if (!game || !game.id || !game.name) return null;
  const exeNames = unique(game.exeNames || []);
  return {
    id: String(game.id),
    name: String(game.name),
    short: String(game.short || game.name.slice(0, 2)),
    category: String(game.category || "其他"),
    tone: String(game.tone || "#5b7cfa"),
    icon: String(game.icon || ""),
    platforms: Array.isArray(game.platforms) && game.platforms.length ? game.platforms : ["pc"],
    steam: game.steam === true,
    steamAppId: game.steamAppId ? Number(game.steamAppId) : null,
    steamFolders: unique(game.steamFolders || []),
    exeNames,
    processes: unique([...(game.processes || []), ...exeNames]),
    domains: unique(game.domains || []),
    pathHints: unique(game.pathHints || []),
    aliases: unique(game.aliases || []),
  };
}

function readCatalog() {
  try {
    const parsed = JSON.parse(fs.readFileSync(CATALOG_PATH, "utf8"));
    const list = Array.isArray(parsed) ? parsed : Array.isArray(parsed.pc) ? parsed.pc : [];
    const games = list.map(normalizeCatalogGame).filter(Boolean);
    if (games.length) return games;
  } catch {}
  return FALLBACK_GAMES.map(normalizeCatalogGame);
}

export const GAMES = readCatalog();

const GAME_MAP = new Map(GAMES.map((game) => [game.id, game]));

// 游戏 id → 已识别到的 exe 路径：接口只回一个图标地址，真正取图标时才用它。
const iconHint = new Map();

export function gameExeHint(id) {
  const key = String(id || "");
  if (iconHint.has(key)) return iconHint.get(key);
  const local = localGames(false, "").find((game) => game.id === key);
  return local?.exePath || null;
}

export function invalidateGamesCache() {
  iconHint.clear();
  invalidateLocalGames();
  resetScanCaches();
}

/** 注册表与全盘目录的探测结果各自有 5 分钟 TTL：手动刷新列表要把它们一起作废。 */
export function resetScanCaches() {
  registryCache = null;
  rootsCache = null;
}

export function getGame(id, steamRoot = "") {
  const key = String(id || "");
  const builtin = GAME_MAP.get(key);
  if (builtin) return builtin;
  // 本机扫描出来的游戏（Steam appid / common 目录）也有 id，连接和启动都要能查到。
  return localGames(false, steamRoot).find((game) => game.id === key) || null;
}

/** 识别到的 exe 就是最准的进程名：清单里没写进程名的游戏，装上以后也能按进程分流。 */
export { baseNameOf } from "./path-utils.js";

export function resolveProcesses(game, savedPaths = {}, detected = null) {
  const names = [...(game?.processes || []), ...(game?.exeNames || [])];
  const saved = savedPaths?.[game?.id];
  if (saved) names.push(baseNameOf(saved));
  const hit = detected || (game ? quickDetect(game, savedPaths) : null);
  if (hit?.path) names.push(baseNameOf(hit.path));
  return unique(names);
}

// 这些目录下的通配规则等于"整盘加速"，必须挡掉，否则按目录分流会误伤所有程序。
const BROAD_DIRS = [
  "c:\\windows", "c:\\program files", "c:\\program files (x86)", "c:\\programdata",
  "c:\\users", "c:\\", "d:\\", "e:\\", "f:\\",
];

function isBroadDir(dir) {
  const text = String(dir || "").trim().toLowerCase().replace(/\//g, "\\").replace(/[\\]+$/, "");
  if (!text) return true;
  if (BROAD_DIRS.includes(text)) return true;
  // 只有 `盘符:\一级目录` 这种也挡掉：范围太大，不可能是单个游戏。
  const segments = text.split("\\").filter(Boolean);
  return segments.length < 2;
}

/**
 * 游戏目录：exe 所在目录 + 已识别的安装根目录。
 * 启动器往往在安装根目录下换名拉起游戏本体，只按 exe 名分流会漏。
 */
export function resolveGameDirs(game, savedPaths = {}, detected = null) {
  const dirs = [];
  const hit = detected || (game ? quickDetect(game, savedPaths) : null);
  const saved = savedPaths?.[game?.id];
  for (const candidate of [hit?.path, saved, hit?.dir, game?.dir]) {
    if (!candidate) continue;
    const text = String(candidate).trim();
    if (!text) continue;
    const dir = /\.exe$/i.test(text) ? path.dirname(text) : text;
    if (isBroadDir(dir)) continue;
    dirs.push(dir);
  }
  return unique(dirs);
}

/**
 * 游戏 profile：进程、安装目录、域名。
 * region 是当前选中区服：区服自己的域名（登录/更新/机房入口）一并并进来，
 * 这样一个游戏的不同区服各走各的规则——国际服域名不该在国服加速时被卷进节点。
 */
export function gameProfile(id, steamRoot = "", savedPaths = null, region = null) {
  const game = getGame(id, steamRoot);
  if (!game) return null;
  const saved = savedPaths && typeof savedPaths === "object" ? savedPaths : { steam: steamRoot };
  const detected = game.installed ? quickDetect(game, saved) : null;
  const regionDomains = region && Array.isArray(region.domains) ? region.domains : [];
  return {
    id: game.id,
    name: game.name,
    processes: resolveProcesses(game, saved, detected),
    dirs: resolveGameDirs(game, saved, detected),
    domains: unique([...(game.domains || []), ...regionDomains]),
    region: region ? { id: region.id, name: region.name, target: region.target } : null,
  };
}

/** 列表接口只需要区服的 id/name/target：域名属于连接时的配置细节，不必传给界面。 */
export function publicRegions(game) {
  return gameRegionsFor(game?.id, game).map((region) => ({ id: region.id, name: region.name, target: region.target }));
}

let registryCache = null;

function registryPrograms() {
  if (registryCache && Date.now() - registryCache.at < 300000) return registryCache.items;
  const script = String.raw`
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$paths = @(
  'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*',
  'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*',
  'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*'
)
Get-ItemProperty -Path $paths -ErrorAction SilentlyContinue |
  Where-Object { $_.DisplayName } |
  Select-Object DisplayName, InstallLocation, DisplayIcon |
  ConvertTo-Json -Compress
`;
  let items = [];
  try {
    const result = spawnSync("powershell", ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script], { encoding: "utf8", windowsHide: true, timeout: 30000 });
    const text = String(result.stdout || "").trim();
    if (text) {
      const parsed = JSON.parse(text);
      items = Array.isArray(parsed) ? parsed : [parsed];
    }
  } catch {}
  registryCache = { at: Date.now(), items };
  return items;
}

/** 注册表匹配关键词：清单里没写 keywords 时，用游戏名和路径线索的目录名兜底。 */
export function registryKeywords(game) {
  if (!game) return [];
  const explicit = Array.isArray(game.keywords) ? game.keywords.filter(Boolean).map(String) : [];
  if (explicit.length) return explicit;
  const hints = (game.pathHints || []).map((hint) => baseNameOf(String(hint)));
  return [game.name, ...hints].filter((item) => item && item.length >= 2);
}

/**
 * 注册表显示名折叠成「只剩字母、数字与汉字」再比：
 * 国际版常常把名字拆成单词（Zenless Zone Zero / Honkai: Star Rail），
 * 按原样做子串匹配永远对不上清单里写的 ZenlessZoneZero。
 */
function foldName(value) {
  return String(value || "").toLowerCase().replace(/[^a-z0-9\u4e00-\u9fa5]+/g, "");
}

/** 注册表条目名能不能认成这款游戏：关键词折叠后做子串匹配（"Zenless Zone Zero" ≈ "ZenlessZoneZero"）。 */
export function registryNameMatches(keywords, displayName) {
  const name = foldName(displayName);
  if (!name) return false;
  return (Array.isArray(keywords) ? keywords : []).some((keyword) => {
    const key = foldName(keyword);
    return key.length >= 2 && name.includes(key);
  });
}

function findInRegistry(game) {
  const keywords = registryKeywords(game);
  if (!keywords.length) return null;
  for (const item of registryPrograms()) {
    if (!registryNameMatches(keywords, item.DisplayName)) continue;
    const candidates = [item.InstallLocation];
    if (item.DisplayIcon) candidates.push(String(item.DisplayIcon).replace(/,\d+$/, "").replace(/^"|"$/g, ""));
    for (const candidate of candidates) {
      const found = findExecutable(candidate, game.exeNames.length ? game.exeNames : [baseNameOf(String(item.DisplayIcon || ""))]);
      if (found) return { path: found, source: "registry" };
    }
  }
  return null;
}

function findExecutable(directory, exeNames, maxDepth = 4) {
  if (!directory) return null;
  const wanted = new Set(exeNames.map((name) => String(name).toLowerCase()).filter(Boolean));
  try {
    if (fs.statSync(directory).isFile()) {
      return wanted.size === 0 || wanted.has(baseNameOf(directory).toLowerCase()) ? directory : null;
    }
  } catch { return null; }
  const queue = [{ dir: directory, depth: 0 }];
  while (queue.length) {
    const current = queue.shift();
    let entries;
    try { entries = fs.readdirSync(current.dir, { withFileTypes: true }); } catch { continue; }
    for (const entry of entries) {
      const full = path.join(current.dir, entry.name);
      if (entry.isFile() && wanted.has(entry.name.toLowerCase())) return full;
      if (entry.isDirectory() && current.depth < maxDepth && !["node_modules", "\$recycle.bin", "system volume information"].includes(entry.name.toLowerCase())) {
        queue.push({ dir: full, depth: current.depth + 1 });
      }
    }
  }
  // 没有已知 exe 名单时，用「最像游戏本体」的规则挑一个（跳过反作弊、安装器、运行库）。
  return wanted.size === 0 ? pickGameExecutable(directory, [], maxDepth) : null;
}

let rootsCache = null;

function driveRoots() {
  if (rootsCache && Date.now() - rootsCache.at < 300000) return rootsCache.paths;
  const roots = [];
  for (let code = 67; code <= 90; code += 1) {
    const drive = String.fromCharCode(code) + ":\\";
    try { if (fs.existsSync(drive)) roots.push(drive); } catch {}
  }
  // 启动器目录也要扫：HoYoPlay（国际服）与米哈游启动器（国服）默认都装在盘符根下的 Launcher\games\，
  // 二游靠这里才认得到；不给注册表线索时也能兜住。
  const subdirs = ["", "Program Files", "Program Files (x86)", "Games", "Game", "WeGameApps", "Epic Games", "Riot Games", "miHoYo Launcher\\games", "HoYoPlay", "HoYoPlay\\games", "SteamLibrary\\steamapps\\common", "游戏"];
  const all = [];
  for (const drive of roots) for (const sub of subdirs) all.push(path.join(drive, sub));
  rootsCache = { at: Date.now(), paths: all };
  return all;
}

function findInSteam(game) {
  if (!Array.isArray(game.steamFolders) || !game.steamFolders.length) return null;
  for (const library of steamLibraries()) {
    for (const folder of game.steamFolders) {
      const found = findExecutable(path.join(library, "steamapps", "common", folder), game.exeNames);
      if (found) return { path: found, source: "steam" };
    }
  }
  return null;
}

function findInCommon(game) {
  if (!game.pathHints || !game.pathHints.length) return null;
  for (const root of driveRoots()) {
    for (const hint of game.pathHints) {
      const candidate = path.join(root, hint);
      if (!fs.existsSync(candidate)) continue;
      const found = findExecutable(candidate, game.exeNames);
      if (found) return { path: found, source: "common" };
    }
  }
  return null;
}

function existsFile(filePath) {
  try { return fs.statSync(filePath).isFile(); } catch { return false; }
}

/** 本机扫描结果建一次索引：几百款清单一趟判定，不能每款都重新扫盘。 */
function buildIndexes(steamRoot = "") {
  const locals = localGames(false, steamRoot);
  const localById = new Map();
  const steamByAppId = new Map();
  // 本机扫描出来的目录名/游戏名 → exe：清单里有目录线索的游戏（没 appid）靠它认出已安装。
  const localByFolder = new Map();
  for (const local of locals) {
    localById.set(local.id, local);
    if (local.appid) steamByAppId.set(String(local.appid), local.exePath);
    for (const name of [local.folder, local.name]) {
      const key = String(name || "").toLowerCase();
      if (key && !localByFolder.has(key)) localByFolder.set(key, local.exePath);
    }
  }
  return { locals, localById, steamByAppId, localByFolder };
}

function detectWith(game, savedPaths, indexes, options = {}) {
  const id = game.id;
  const local = indexes.localById.get(id);
  if (local) return { path: local.exePath, source: "local" };
  const saved = savedPaths?.[id];
  if (saved && existsFile(saved)) return { path: saved, source: "manual" };
  if (game.steam) {
    const info = steamInfo(savedPaths?.steam || "");
    return info.installed ? { path: info.steamExe, source: "steam" } : null;
  }
  // 清单里的 Steam 游戏：appid 就是最准的线索，不用去猜目录名。
  if (game.steamAppId) {
    const exePath = indexes.steamByAppId.get(String(game.steamAppId));
    if (exePath) return { path: exePath, source: "steam" };
    // 自动抓来的 Steam 游戏只有 appid，没装就是没装，不必再翻注册表和全盘目录。
    if (id.startsWith("steam-")) return null;
  }
  // 没有 appid 的国内网游：用清单里的目录线索去匹配本机扫描结果，避免同一个游戏
  // 既出现在清单里、又作为"本机游戏"重复出现一遍。
  for (const hint of [...(game.steamFolders || []), ...(game.pathHints || []).map((item) => baseNameOf(String(item)))]) {
    const exePath = indexes.localByFolder?.get(String(hint).toLowerCase());
    if (exePath) return { path: exePath, source: "local" };
  }
  if (options.fast) return null;
  return findInSteam(game) || findInRegistry(game) || findInCommon(game) || null;
}

function quickDetect(game, savedPaths) {
  try {
    return detectWith(game, savedPaths, buildIndexes(savedPaths?.steam || ""), { fast: true });
  } catch {
    return null;
  }
}

export function detectGame(id, savedPaths = {}) {
  const key = String(id || "");
  const game = GAME_MAP.get(key);
  const indexes = buildIndexes(savedPaths.steam || "");
  if (game) return detectWith(game, savedPaths, indexes);
  const local = indexes.localById.get(key);
  return local ? { path: local.exePath, source: "local" } : null;
}

function samePath(left, right) {
  try { return path.resolve(left).toLowerCase() === path.resolve(right).toLowerCase(); } catch { return false; }
}

/**
 * 把扫描到的本机游戏并进内置清单：
 * - 清单里已有的（CS2、街霸6 这类）补上真实安装路径与 appid，仍然只出现一次；
 * - 清单里没有的（新发售、没进热销榜的）作为「本机游戏」追加，左栏游戏库才能看到。
 */
function mergeLocalGames(catalog, scanned) {
  const extras = [];
  for (const item of scanned) {
    const folders = [item.folder, item.name].map((value) => String(value || "").toLowerCase());
    const target = catalog.find((game) => {
      if (game.steamAppId && item.appid && String(game.steamAppId) === String(item.appid)) return true;
      const hints = [...(game.steamFolders || []), ...(game.pathHints || []).map((hint) => baseNameOf(String(hint)))];
      if (hints.some((hint) => folders.includes(String(hint).toLowerCase()))) return true;
      return game.detectedPath ? samePath(game.detectedPath, item.exePath) : false;
    });
    if (target) {
      target.installed = true;
      if (!target.detectedPath || target.source !== "manual") target.detectedPath = item.exePath;
      if (target.source !== "manual") target.source = item.source;
      target.steamAppId = item.appid || target.steamAppId || null;
      target.steamFolder = item.folder;
      continue;
    }
    // 同一个 Steam 游戏可能既以 appid 进了清单、又被本机扫描当成"清单外的游戏"：
    // 按 appid 再认一次，避免它在左栏出现两次。
    if (item.appid) {
      const sameApp = catalog.find((game) => game.steamAppId && String(game.steamAppId) === String(item.appid));
      if (sameApp) {
        sameApp.installed = true;
        sameApp.detectedPath = sameApp.detectedPath || item.exePath;
        continue;
      }
    }
    // 再按安装目录比一次：清单条目可能没有 appid 也没有目录线索，只有历史识别到的路径。
    const byDir = catalog.find((game) => game.detectedPath && samePath(path.dirname(String(game.detectedPath)), path.dirname(String(item.exePath))));
    if (byDir) {
      if (!byDir.detectedPath) byDir.detectedPath = item.exePath;
      continue;
    }
    // anchors 是合并对账用的别名（目录名/游戏名），接口返回前会删掉。
    extras.push({ ...item, localGame: true, anchors: [item.folder, item.name].map((value) => String(value || "").toLowerCase()).filter(Boolean) });
  }
  return extras;
}

export function catalogEntry(game, index, detected, savedPaths) {
  return {
    id: game.id, name: game.name, short: game.short, category: game.category, tone: game.tone,
    // 没有官方封面的已安装游戏，退回 exe 自带图标；都没装就是空（列表不会出现）。
    icon: game.icon || "",
    detectedPath: detected?.path || null,
    installed: Boolean(detected),
    source: detected?.source || null,
    steamAppId: game.steamAppId, steamFolders: game.steamFolders, pathHints: game.pathHints,
    processes: resolveProcesses(game, savedPaths, detected), steam: Boolean(game.steam),
    // 区服列表随游戏一起回给界面：没有区服的（单机/社区服游戏）是空数组，界面就不显示选择。
    regions: publicRegions(game),
    aliases: game.aliases, order: index,
  };
}

/** 内置清单里的一款游戏是否装在本机（只看快路径：本机扫描索引 / 手动路径 / appid）。 */
export function detectInstalled(game, savedPaths = {}, indexes = null) {
  try { return detectWith(game, savedPaths, indexes || buildIndexes(savedPaths.steam || ""), { fast: true }); } catch { return null; }
}

export function localExtras(savedPaths = {}, catalog = null, scanned = null) {
  // 默认拿真实清单对账：清单里已有的游戏（哪怕只有 appid）不该再作为"本机游戏"重复出现。
  const list = catalog || GAMES;
  const localList = scanned || localGames(false, savedPaths.steam || "");
  const extras = mergeLocalGames(list, localList);
  // 认到 exe 的备用路径要先记下：给图标懒加载用，返回给界面的条目本身不携带。
  extras.forEach((extra) => { if (extra.detectedPath) iconHint.set(extra.id, extra.detectedPath); });
  // 兜底去重：同一个游戏可能经由多个库目录被扫到，接口里不能出现两次。
  const uniqueExtras = [];
  const seenIds = new Set();
  for (const extra of extras) {
    const key = extra.id || String(extra.name || "");
    if (seenIds.has(key)) continue;
    seenIds.add(key);
    uniqueExtras.push(extra);
  }
  return uniqueExtras.map((extra) => {
    const copy = { ...extra };
    delete copy.anchors;
    delete copy.appid;
    delete copy.folder;
    delete copy.exePath;
    delete copy.exeName;
    delete copy.dir;
    delete copy.localGame;
    return copy;
  });
}

export function sortGames(games) {
  // 已安装的排前面；同组内保持清单原顺序（种子在前、Steam 热销榜在后）。
  const merged = [...games];
  merged.sort((left, right) => (Number(right.installed) - Number(left.installed)) || ((left.order ?? 9999) - (right.order ?? 9999)));
  return merged.map(({ order, ...game }) => game);
}

/** 列表指纹：id + 识别到的路径。变了才需要让界面重新拉一次，避免无意义重建左栏。 */
export function gamesSignature(games) {
  return (games || []).map((game) => String(game.id || "") + "@" + String(game.detectedPath || "")).join("|");
}

/**
 * 把后台全量扫描结果并回游戏库：
 * - 库里已有的条目补图标与进程名（界面不闪、不重排）；
 * - 扫描到但库里还没有的直接加进去。只有全量扫描才查注册表与启动器目录，
 *   经 HoYoPlay 装的绝区零国际服、没走 Steam 的国内网游都靠这一步才进得了左栏。
 */
export function mergeScannedGames(current = [], scanned = []) {
  const list = Array.isArray(current) ? current : [];
  const fresh = new Map((scanned || []).filter(Boolean).map((game) => [game.id, game]));
  const merged = list.map((game) => {
    const found = fresh.get(game.id);
    if (!found) return game;
    fresh.delete(game.id);
    return { ...game, icon: game.icon || found.icon || "", processes: found.processes || game.processes };
  });
  const added = [...fresh.values()].filter((game) => game.installed);
  return [...merged, ...added];
}

/**
 * 全量对账：把清单每一款都判定一遍并取图标。
 * 这是启动预热（后台）用的重量级路径，不再出现在任何接口的同步调用链里。
 */
export function detectAllGames(savedPaths = {}, options = {}) {
  const indexes = buildIndexes(savedPaths.steam || "");
  const withIcons = options.withIcons !== false;
  const catalog = GAMES.map((game, index) => {
    let detected = null;
    try { detected = detectWith(game, savedPaths, indexes); } catch {}
    const entry = catalogEntry(game, index, detected, savedPaths);
    if (withIcons && !entry.icon && detected?.path) entry.icon = exeIconDataUri(detected.path);
    return entry;
  });
  const extras = localExtras(savedPaths, catalog, indexes.locals);
  // 主线程同步阶段只更新了"已安装"的那几款；清单里其余条目直接对账一遍，
  // 把它们的安装目录也登记下来，之后再拿本机游戏做一次对账。
  const claimedDirs = new Set();
  const claimedFolders = new Set();
  for (const entry of catalog) {
    if (!entry.installed || !entry.detectedPath) continue;
    claimedDirs.add(path.dirname(String(entry.detectedPath)).toLowerCase());
  }
  for (const game of GAMES) {
    for (const hint of [...(game.steamFolders || []), ...(game.pathHints || []).map((item) => baseNameOf(String(item)))]) {
      claimedFolders.add(String(hint).toLowerCase());
    }
  }
  const keptExtras = extras.filter((extra) => {
    if (claimedDirs.has(path.dirname(String(extra.detectedPath || "")).toLowerCase())) return false;
    return !(extra.anchors || []).some((anchor) => claimedFolders.has(anchor));
  });
  // 清单外的本机游戏（新发售/没进热销榜）同样用 exe 图标，别再显示默认图。
  if (withIcons) {
    for (const extra of keptExtras) {
      if (!extra.icon || extra.icon === "/icon.svg") {
        const uri = extra.detectedPath ? exeIconDataUri(extra.detectedPath) : "";
        if (uri) extra.icon = uri;
      }
    }
  }
  const all = sortGames([...catalog, ...keptExtras]);
  // anchors 只用于对账，不往接口外面带。
  return all.map(({ anchors, ...game }) => game);
}

export function validateGamePath(filePath) {
  const resolved = path.resolve(String(filePath || "").trim().replace(/^"|"$/g, ""));
  if (!fs.existsSync(resolved)) throw new Error("路径不存在: " + resolved);
  if (!fs.statSync(resolved).isFile()) throw new Error("请选择游戏的可执行文件（.exe）");
  if (path.extname(resolved).toLowerCase() !== ".exe") throw new Error("请选择 .exe 可执行文件");
  return resolved;
}

export function launchGame(filePath) {
  const resolved = validateGamePath(filePath);
  // 经 shell 启动（explorer），子进程不会继承本程序的管理员权限：
  // 以管理员跑 TUN 时，直接 spawn 会让游戏连不上普通权限的 Steam 客户端。
  return { ...launchDetached(resolved), path: resolved };
}

export function gameBrowseFilter(game) {
  return game?.steam ? "Steam (steam.exe)|steam.exe|可执行文件 (*.exe)|*.exe" : "可执行文件 (*.exe)|*.exe|所有文件 (*.*)|*.*";
}

export { browseForExecutable };