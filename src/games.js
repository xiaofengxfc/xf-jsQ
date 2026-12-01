import fs from "node:fs";
import path from "node:path";
import { spawn, spawnSync } from "node:child_process";
import { browseForExecutable, launchDetached, steamInfo, steamLibraries } from "./steam.js";
import { localGames } from "./local-games.js";

const STEAM_DOMAINS = [
  "steampowered.com",
  "steamcommunity.com",
  "steamstatic.com",
  "steamcontent.com",
  "steamserver.net",
  "steamusercontent.com",
  "steam-chat.com",
  "steamgames.com",
  "steamchina.com",
  "steambroadcast.akamaized.net",
];

export const GAMES = [
  { id: "steam", name: "Steam 平台", short: "S", category: "平台", tone: "#1b2838", steam: true,
    processes: ["steam.exe", "steamwebhelper.exe", "steamservice.exe"], domains: STEAM_DOMAINS,
    exeNames: ["steam.exe"], pathHints: [] },
  { id: "superanimalroyale", name: "超级大动物逃杀", short: "SAR", category: "战术竞技", tone: "#ff8a3d",
    processes: ["Super Animal Royale.exe"], domains: [], exeNames: ["Super Animal Royale.exe"],
    steamFolders: ["Super Animal Royale"], pathHints: ["Super Animal Royale"] },
  { id: "sf6", name: "街霸6", short: "SF6", category: "格斗", tone: "#e23a3a",
    processes: ["StreetFighter6.exe"], domains: [], exeNames: ["StreetFighter6.exe"],
    steamFolders: ["Street Fighter 6"], pathHints: ["Street Fighter 6"] },
  { id: "lol", name: "英雄联盟", short: "LOL", category: "MOBA", tone: "#2f6bff",
    processes: ["League of Legends.exe", "LeagueClient.exe"], domains: [],
    exeNames: ["League of Legends.exe", "LeagueClient.exe"],
    pathHints: ["Riot Games\\League of Legends", "WeGameApps\\英雄联盟", "腾讯游戏\\英雄联盟"] },
  { id: "valorant", name: "无畏契约", short: "VAL", category: "FPS", tone: "#ff4655",
    processes: ["VALORANT-Win64-Shipping.exe", "VALORANT.exe"], domains: [],
    exeNames: ["VALORANT.exe", "VALORANT-Win64-Shipping.exe"],
    pathHints: ["Riot Games\\VALORANT\\live", "Riot Games\\VALORANT"] },
  { id: "genshin", name: "原神", short: "原", category: "开放世界", tone: "#4aa8ff",
    processes: ["YuanShen.exe", "GenshinImpact.exe"], domains: [],
    exeNames: ["YuanShen.exe", "GenshinImpact.exe"],
    pathHints: ["Genshin Impact", "原神", "miHoYo Launcher\\games\\Genshin Impact Game"] },
  { id: "starrail", name: "崩坏：星穹铁道", short: "星", category: "回合制", tone: "#7b61ff",
    processes: ["StarRail.exe"], domains: [], exeNames: ["StarRail.exe"],
    pathHints: ["Star Rail", "崩坏：星穹铁道", "miHoYo Launcher\\games\\Star Rail Game"] },
  { id: "zzz", name: "绝区零", short: "绝", category: "动作", tone: "#f5a623",
    processes: ["ZenlessZoneZero.exe"], domains: [], exeNames: ["ZenlessZoneZero.exe"],
    pathHints: ["ZenlessZoneZero", "绝区零", "miHoYo Launcher\\games\\ZenlessZoneZero Game"] },
  { id: "cs2", name: "CS2", short: "CS2", category: "FPS", tone: "#f0a500",
    processes: ["cs2.exe"], domains: [], exeNames: ["cs2.exe"],
    steamFolders: ["Counter-Strike Global Offensive"], pathHints: ["Counter-Strike Global Offensive", "CS2"] },
  { id: "dota2", name: "DOTA2", short: "D2", category: "MOBA", tone: "#c23c2a",
    processes: ["dota2.exe"], domains: [], exeNames: ["dota2.exe"],
    steamFolders: ["dota 2 beta"], pathHints: ["dota 2 beta", "Dota 2"] },
  { id: "pubg", name: "PUBG", short: "PUBG", category: "战术竞技", tone: "#e8a020",
    processes: ["TslGame.exe"], domains: [], exeNames: ["TslGame.exe"],
    steamFolders: ["PUBG"], pathHints: ["PUBG", "PUBG BATTLEGROUNDS"] },
  { id: "apex", name: "APEX 英雄", short: "APEX", category: "FPS", tone: "#da292a",
    processes: ["r5apex.exe"], domains: [], exeNames: ["r5apex.exe"],
    steamFolders: ["Apex Legends"], pathHints: ["Apex Legends"] },
  { id: "naraka", name: "永劫无间", short: "永", category: "动作竞技", tone: "#d84b3a",
    processes: ["NarakaBladepoint.exe"], domains: [], exeNames: ["NarakaBladepoint.exe"],
    steamFolders: ["Naraka Bladepoint"], pathHints: ["Naraka Bladepoint", "永劫无间"] },
  { id: "deltaforce", name: "三角洲行动", short: "Δ", category: "射击", tone: "#3b7f64",
    processes: ["DeltaForceClient-Win64-Shipping.exe", "DeltaForce.exe"], domains: [],
    exeNames: ["DeltaForceClient-Win64-Shipping.exe", "DeltaForce.exe"],
    pathHints: ["Delta Force", "DeltaForce", "三角洲行动"] },
  { id: "overwatch", name: "守望先锋", short: "OW", category: "FPS", tone: "#f99e1a",
    processes: ["Overwatch.exe"], domains: [], exeNames: ["Overwatch.exe"],
    steamFolders: ["Overwatch"], pathHints: ["Overwatch", "守望先锋"] },
  { id: "r6", name: "彩虹六号：围攻", short: "R6", category: "FPS", tone: "#2f6fb0",
    processes: ["RainbowSix.exe"], domains: [], exeNames: ["RainbowSix.exe"],
    steamFolders: ["Tom Clancy's Rainbow Six Siege"], pathHints: ["Tom Clancy's Rainbow Six Siege", "Rainbow Six Siege"] },
  { id: "palworld", name: "幻兽帕鲁", short: "帕", category: "开放世界", tone: "#55a868",
    processes: ["Palworld-Win64-Shipping.exe"], domains: [], exeNames: ["Palworld-Win64-Shipping.exe"],
    steamFolders: ["Palworld"], pathHints: ["Palworld"] },
  { id: "destiny2", name: "命运 2", short: "D2", category: "FPS", tone: "#8c5bd8",
    processes: ["destiny2.exe"], domains: [], exeNames: ["destiny2.exe"],
    steamFolders: ["Destiny 2"], pathHints: ["Destiny 2"] },
  { id: "warframe", name: "星际战甲", short: "WF", category: "射击", tone: "#3e8ed0",
    processes: ["Warframe.x64.exe"], domains: [], exeNames: ["Warframe.x64.exe"],
    steamFolders: ["Warframe"], pathHints: ["Warframe"] },
];

const GAME_MAP = new Map(GAMES.map((game) => [game.id, game]));

export function getGame(id, steamRoot = "") {
  const key = String(id || "");
  const builtin = GAME_MAP.get(key);
  if (builtin) return builtin;
  // 本机扫描出来的游戏（Steam appid / common 目录）也有 id，连接和启动都要能查到。
  // steamRoot 用设置里的 Steam 路径，避免自定义安装目录时查不到。
  return localGames(false, steamRoot).find((game) => game.id === key) || null;
}

export function gameProfile(id, steamRoot = "") {
  const game = getGame(id, steamRoot);
  if (!game) return null;
  const processes = [...new Set((game.processes || []).map((name) => String(name || "").trim()).filter(Boolean))];
  return { id: game.id, name: game.name, processes, domains: game.domains || [] };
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
  const hints = (game.pathHints || []).map((hint) => path.basename(String(hint)));
  return [game.name, ...hints].filter((item) => item && item.length >= 2);
}

function findInRegistry(game) {
  // 以前这里直接读 game.keywords，但清单里从来没有这个字段，注册表探测等于没跑。
  const keywords = registryKeywords(game);
  if (!keywords.length) return null;
  for (const item of registryPrograms()) {
    const name = String(item.DisplayName || "").toLowerCase();
    if (!keywords.some((keyword) => name.includes(keyword.toLowerCase()))) continue;
    const candidates = [item.InstallLocation];
    if (item.DisplayIcon) candidates.push(String(item.DisplayIcon).replace(/,\d+$/, "").replace(/^"|"$/g, ""));
    for (const candidate of candidates) {
      const found = findExecutable(candidate, game.exeNames);
      if (found) return { path: found, source: "registry" };
    }
  }
  return null;
}

function findExecutable(directory, exeNames, maxDepth = 4) {
  if (!directory) return null;
  try {
    if (fs.statSync(directory).isFile()) {
      return exeNames.some((exe) => exe.toLowerCase() === path.basename(directory).toLowerCase()) ? directory : null;
    }
  } catch { return null; }
  const wanted = new Set(exeNames.map((name) => name.toLowerCase()));
  const queue = [{ dir: directory, depth: 0 }];
  while (queue.length) {
    const current = queue.shift();
    let entries;
    try { entries = fs.readdirSync(current.dir, { withFileTypes: true }); } catch { continue; }
    for (const entry of entries) {
      const full = path.join(current.dir, entry.name);
      if (entry.isFile() && wanted.has(entry.name.toLowerCase())) return full;
      if (entry.isDirectory() && current.depth < maxDepth && !["node_modules", "$recycle.bin", "system volume information"].includes(entry.name.toLowerCase())) {
        queue.push({ dir: full, depth: current.depth + 1 });
      }
    }
  }
  return null;
}

function driveRoots() {
  const roots = [];
  for (let code = 67; code <= 90; code += 1) {
    const drive = String.fromCharCode(code) + ":\\";
    try { if (fs.existsSync(drive)) roots.push(drive); } catch {}
  }
  const subdirs = ["", "Program Files", "Program Files (x86)", "Games", "Game", "WeGameApps", "Epic Games", "Riot Games", "miHoYo Launcher\\games", "SteamLibrary\\steamapps\\common"];
  const all = [];
  for (const drive of roots) for (const sub of subdirs) all.push(path.join(drive, sub));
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
  for (const root of driveRoots()) {
    for (const hint of game.pathHints || []) {
      const found = findExecutable(path.join(root, hint), game.exeNames);
      if (found) return { path: found, source: "common" };
    }
  }
  return null;
}

export function detectGame(id, savedPaths = {}) {
  // 本机扫描到的游戏路径由扫描结果直接给出，不再走注册表/目录猜测。
  const local = localGames(false, savedPaths.steam || "").find((game) => game.id === String(id || ""));
  if (local) return { path: local.exePath, source: "local" };
  const game = GAME_MAP.get(String(id || ""));
  if (!game) return null;
  if (game.steam) {
    const info = steamInfo(savedPaths[id] || "");
    return info.installed ? { path: info.steamExe, source: "steam" } : null;
  }
  const saved = savedPaths[id];
  if (saved && fs.existsSync(saved)) return { path: saved, source: "manual" };
  return findInSteam(game) || findInRegistry(game) || findInCommon(game) || null;
}

function samePath(left, right) {
  try { return path.resolve(left).toLowerCase() === path.resolve(right).toLowerCase(); } catch { return false; }
}

/**
 * 把扫描到的本机 Steam 游戏并进内置清单：
 * - 清单里已有的（CS2、街霸6 这类）补上真实安装路径与 appid，仍然只出现一次；
 * - 清单里没有的（RE4、PBZ 这类）作为「本机游戏」追加，左栏游戏库才能看到。
 */
function mergeLocalGames(catalog, scanned) {
  const extras = [];
  for (const item of scanned) {
    const folders = [item.folder, item.name].map((value) => String(value || "").toLowerCase());
    const target = catalog.find((game) => {
      if (game.steamAppId && item.appid && String(game.steamAppId) === String(item.appid)) return true;
      const hints = [...(game.steamFolders || []), ...(game.pathHints || []).map((hint) => path.basename(String(hint)))];
      if (hints.some((hint) => folders.includes(String(hint).toLowerCase()))) return true;
      return game.detectedPath ? samePath(game.detectedPath, item.exePath) : false;
    });
    if (target) {
      target.installed = true;
      if (!target.detectedPath || target.source !== "manual") target.detectedPath = item.exePath;
      if (target.source !== "manual") target.source = item.source;
      target.steamAppId = item.appid || null;
      target.steamFolder = item.folder;
      continue;
    }
    extras.push({ ...item, localGame: true });
  }
  return extras;
}

export function detectAllGames(savedPaths = {}) {
  const catalog = GAMES.map((game) => {
    let detected = null;
    try { detected = detectGame(game.id, savedPaths); } catch {}
    return {
      id: game.id, name: game.name, short: game.short, category: game.category, tone: game.tone,
      icon: "/game-icons/" + game.id + ".png",
      installed: Boolean(detected), detectedPath: detected?.path || null, source: detected?.source || null,
      steamFolders: game.steamFolders || [], pathHints: game.pathHints || [],
      processes: game.processes || [], steam: Boolean(game.steam),
    };
  });
  let scanned = [];
  try { scanned = localGames(false, savedPaths.steam || ""); } catch {}
  return [...catalog, ...mergeLocalGames(catalog, scanned)];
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
