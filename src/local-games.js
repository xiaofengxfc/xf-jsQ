// 本机游戏扫描：Steam 各库的 appmanifest + steamapps/common 目录。
// 目的：左栏「游戏库」要显示本机真正下载了的游戏，而不是只显示内置清单里那 18 款。
import fs from "node:fs";
import path from "node:path";
import { listSteamApps, steamLibraries } from "./steam.js";
import { baseNameOf } from "./path-utils.js";

const SKIP_DIRS = new Set([
  "steamworks shared",
  "steamworks common redistributables",
  "steam controller configs",
  "steam linux runtime",
  "proton",
  "proton hotfix",
  "proton experimental",
  "_commonredist",
  "commonredist",
  "redist",
  "redistributables",
  "directx",
  "dotnet",
  "support",
  "installers",
  "easyanticheat",
  "battleye",
  "compiler",
  "node_modules",
  "sdk",
  "toolchain",
  ".git",
]);

const SKIP_EXE = /^(unins\d*|uninstall|setup|install(er)?|vcredist.*|vc_redist.*|dxsetup|dxwebsetup|directx.*|dotnet.*|ndp\d.*|oalinst|ue4prereqsetup.*|ue5prereqsetup.*|easyanticheat.*|eac_.*|battleye.*|steamerrorreporter|steamservice|steamwebhelper|steamworks.*|notification_helper|.*crash.*|tsc|node|python3?|java|javaw|git|bash|sh|cmd|powershell|7z|7za|curl|wget)\.exe$/i;

// 只有工具类目录里的 exe 才整体跳过；游戏自己的 mod 目录可能还有启动器，不能一刀切。
const TOOL_DIRS = new Set(["compiler", "node_modules", "sdk", "toolchain", ".git", "redist", "_commonredist"]);

const TONES = ["#5b7cfa", "#3aa675", "#d8862c", "#b8568c", "#2f8fb3", "#7b61c9", "#c05a4a", "#4d8a2f"];

function normalize(value) {
  return String(value || "").trim().toLowerCase().replace(/[^a-z0-9\u4e00-\u9fa5]+/g, " ").trim();
}

function shortOf(name) {
  const text = String(name || "").trim();
  if (!text) return "?";
  const ascii = text.match(/[A-Za-z0-9]+/);
  if (ascii && ascii[0].length >= 2) return ascii[0].slice(0, 3).toUpperCase();
  return text.slice(0, 1);
}

function toneOf(name) {
  let sum = 0;
  for (const char of String(name)) sum = (sum + char.codePointAt(0)) % 9973;
  return TONES[sum % TONES.length];
}

function slugify(name) {
  const slug = String(name || "game").toLowerCase()
    .replace(/[^a-z0-9\u4e00-\u9fa5]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 24);
  return slug || "game";
}

function hashOf(text) {
  let hash = 0;
  for (const char of String(text)) hash = (hash * 31 + char.codePointAt(0)) | 0;
  return Math.abs(hash).toString(36).slice(0, 5);
}

/** 在游戏目录里挑最像游戏本体的可执行文件：跳过反作弊、安装器和运行库。 */
export function pickGameExecutable(directory, hints = [], maxDepth = 3) {
  if (!directory) return null;
  const wanted = [...hints, baseNameOf(directory)].map(normalize).filter(Boolean);
  const queue = [{ dir: directory, depth: 0 }];
  let best = null;
  while (queue.length) {
    const current = queue.shift();
    let entries = [];
    try { entries = fs.readdirSync(current.dir, { withFileTypes: true }); } catch { continue; }
    for (const entry of entries) {
      const full = path.join(current.dir, entry.name);
      if (entry.isDirectory()) {
        if (current.depth < maxDepth && !SKIP_DIRS.has(entry.name.toLowerCase()) && !TOOL_DIRS.has(entry.name.toLowerCase())) {
          queue.push({ dir: full, depth: current.depth + 1 });
        }
        continue;
      }
      if (!entry.isFile() || path.extname(entry.name).toLowerCase() !== ".exe") continue;
      if (SKIP_EXE.test(entry.name)) continue;
      let size = 0;
      try { size = fs.statSync(full).size; } catch { continue; }
      if (size < 64 * 1024) continue;
      const base = normalize(String(entry.name).replace(/\.exe$/i, ""));
      let score = Math.log10(size) * 4 - current.depth * 3;
      if (wanted.some((item) => item && (base.includes(item) || item.includes(base)))) score += 40;
      if (!best || score > best.score) best = { path: full, score };
    }
  }
  return best ? best.path : null;
}

/**
 * 扫描本机 Steam 游戏：先读 appmanifest（可拿到 appid，能走 Steam 启动），
 * 再补扫 common 下没有 manifest 的目录（已下载但 Steam 没登记的也让它出现在游戏库）。
 */
export function scanSteamGames({ steamRoot = "" } = {}) {
  const apps = listSteamApps(steamRoot);
  const covered = new Set(apps.map((app) => path.resolve(app.dir).toLowerCase()));
  const games = [];
  for (const app of apps) {
    const exePath = pickGameExecutable(app.dir, [app.installdir, app.name]);
    if (!exePath) continue;
    games.push({
      id: "steam-" + app.appid,
      appid: app.appid,
      name: app.name || app.installdir,
      folder: app.installdir,
      dir: app.dir,
      exePath,
      exeName: baseNameOf(exePath),
      source: "steam",
      registered: true,
    });
  }
  const seenExe = new Set(games.map((game) => game.exePath.toLowerCase()));
  for (const library of steamLibraries(steamRoot)) {
    const common = path.join(library, "steamapps", "common");
    let entries = [];
    try { entries = fs.readdirSync(common, { withFileTypes: true }); } catch { continue; }
    for (const entry of entries) {
      if (!entry.isDirectory()) continue;
      if (SKIP_DIRS.has(entry.name.toLowerCase())) continue;
      const dir = path.join(common, entry.name);
      if (covered.has(path.resolve(dir).toLowerCase())) continue;
      const exePath = pickGameExecutable(dir, [entry.name]);
      if (!exePath) continue;
      if (seenExe.has(exePath.toLowerCase())) continue;
      seenExe.add(exePath.toLowerCase());
      games.push({
        id: "local-" + slugify(entry.name) + "-" + hashOf(dir),
        appid: null,
        name: entry.name.replace(/[_]+/g, " ").replace(/\s+/g, " ").trim(),
        folder: entry.name,
        dir,
        exePath,
        exeName: baseNameOf(exePath),
        source: "steam-folder",
        registered: false,
      });
    }
  }
  // 同一个游戏可能经由多个库目录被扫到（软链接、vdf 里大小写不同的同一路径）：
  // 按规范化 exe 路径与 id 去重，别在列表里出现两次。
  const unique = [];
  const seenPaths = new Set();
  const seenIds = new Set();
  for (const game of games) {
    const pathKey = path.resolve(game.exePath).toLowerCase();
    if (seenPaths.has(pathKey) || seenIds.has(game.id)) continue;
    seenPaths.add(pathKey);
    seenIds.add(game.id);
    unique.push(game);
  }
  return unique.map((game) => ({
    ...game,
    short: shortOf(game.name),
    category: "本机游戏",
    tone: toneOf(game.name),
    icon: "/icon.svg",
    installed: true,
    detectedPath: game.exePath,
    processes: [game.exeName],
    local: true,
  }));
}

let scanCache = null;

/** 带缓存的本机游戏清单，避免每次状态轮询都扫盘。 */
export function localGames(force = false, steamRoot = "") {
  const now = Date.now();
  if (!force && scanCache && now - scanCache.at < 60000 && scanCache.steamRoot === String(steamRoot || "")) {
    return scanCache.games;
  }
  let games = [];
  try { games = scanSteamGames({ steamRoot }); } catch { games = []; }
  scanCache = { at: now, steamRoot: String(steamRoot || ""), games };
  return games;
}

export function invalidateLocalGames() {
  scanCache = null;
}
