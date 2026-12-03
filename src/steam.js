import fs from "node:fs";
import path from "node:path";
import { spawn, spawnSync } from "node:child_process";
import { baseNameOf } from "./path-utils.js";

function regQuery(key, value) {
  const result = spawnSync("reg", ["query", key, "/v", value], { encoding: "utf8", windowsHide: true, timeout: 15000 });
  if (result.status !== 0) return null;
  const match = String(result.stdout || "").match(new RegExp(value + "\\s+REG_SZ\\s+(.+)$", "m"));
  return match ? match[1].trim() : null;
}

export function resolveSteamRoot(input) {
  if (!input) return null;
  let target = path.resolve(String(input).trim().replace(/^"|"$/g, ""));
  try {
    if (fs.statSync(target).isFile()) target = path.dirname(target);
  } catch {
    return null;
  }
  for (const candidate of [target, path.dirname(target)]) {
    if (fs.existsSync(path.join(candidate, "steam.exe")) || fs.existsSync(path.join(candidate, "Steam.exe"))) {
      return candidate;
    }
  }
  return null;
}

let rootCache = null;

export function findSteamRoot() {
  if (rootCache && Date.now() - rootCache.at < 300000) return rootCache.root;
  const candidates = [];
  for (const [key, value] of [
    ["HKCU\\Software\\Valve\\Steam", "SteamPath"],
    ["HKLM\\SOFTWARE\\WOW6432Node\\Valve\\Steam", "InstallPath"],
    ["HKLM\\SOFTWARE\\Valve\\Steam", "InstallPath"],
  ]) {
    const found = regQuery(key, value);
    if (found) candidates.push(found.replace(/\//g, "\\"));
  }
  for (const base of [
    "C:\\Program Files (x86)\\Steam",
    "C:\\Program Files\\Steam",
    "D:\\Steam",
    "D:\\Program Files (x86)\\Steam",
    "E:\\Steam",
  ]) candidates.push(base);
  for (const candidate of candidates) {
    const root = resolveSteamRoot(candidate);
    if (root) {
      rootCache = { at: Date.now(), root };
      return root;
    }
  }
  rootCache = { at: Date.now(), root: null };
  return null;
}

export function steamExePath(root) {
  if (!root) return null;
  for (const name of ["steam.exe", "Steam.exe"]) {
    const candidate = path.join(root, name);
    if (fs.existsSync(candidate)) return candidate;
  }
  return null;
}

export function steamInfo(customPath) {
  const root = resolveSteamRoot(customPath) || findSteamRoot();
  if (!root) return { installed: false, steamPath: null, steamExe: null };
  return { installed: true, steamPath: root, steamExe: steamExePath(root) };
}

export function launchSteam(customPath) {
  const info = steamInfo(customPath);
  if (!info.installed || !info.steamExe) throw new Error("没有找到 Steam，请先选择 steam.exe 的路径");
  // 同样经 shell 打开，避免以管理员身份启动 Steam（会让后续游戏一起变成管理员进程）。
  const child = spawn("explorer.exe", ["steam://open/main"], { detached: true, stdio: "ignore", windowsHide: true });
  child.unref();
  return { pid: child.pid, path: info.steamExe, url: "steam://open/main" };
}

export function validateExecutable(filePath) {
  const resolved = path.resolve(String(filePath || "").trim().replace(/^"|"$/g, ""));
  if (!fs.existsSync(resolved)) throw new Error("路径不存在: " + resolved);
  if (!fs.statSync(resolved).isFile()) throw new Error("请选择一个可执行文件");
  if (path.extname(resolved).toLowerCase() !== ".exe") throw new Error("请选择 .exe 可执行文件");
  return resolved;
}

export function browseForExecutable(title = "选择 Steam 安装目录中的 steam.exe", filter = "Steam (steam.exe)|steam.exe|可执行文件 (*.exe)|*.exe") {
  const safeTitle = String(title).replace(/'/g, "''").replace(/[\r\n]/g, " ");
  const script = [
    "Add-Type -AssemblyName System.Windows.Forms",
    "$dialog = New-Object System.Windows.Forms.OpenFileDialog",
    "$dialog.Title = '" + safeTitle + "'",
    "$dialog.Filter = '" + filter + "'",
    "$dialog.CheckFileExists = $true",
    "if ($dialog.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { [Console]::Out.Write($dialog.FileName) }",
  ].join("; ");
  const result = spawnSync("powershell", ["-NoProfile", "-STA", "-ExecutionPolicy", "Bypass", "-Command", script], {
    encoding: "utf8",
    windowsHide: true,
    timeout: 300000,
  });
  const selected = String(result.stdout || "").trim();
  return selected || null;
}

const SKIP_STEAM_DIRS = new Set([
  "steamworks shared",
  "steamworks common redistributables",
  "steam controller configs",
  "steam linux runtime",
  "proton",
  "proton hotfix",
  "proton experimental",
]);

let librariesCache = null;

/** 所有 Steam 库目录（含 libraryfolders.vdf 里登记的其它盘），带 5 分钟缓存。 */
export function steamLibraries(customPath = "") {
  const now = Date.now();
  if (librariesCache && now - librariesCache.at < 300000 && librariesCache.custom === String(customPath || "")) {
    return librariesCache.paths;
  }
  const info = steamInfo(customPath);
  if (!info.installed) return [];
  const libraries = new Set([info.steamPath]);
  try {
    const text = fs.readFileSync(path.join(info.steamPath, "steamapps", "libraryfolders.vdf"), "utf8");
    for (const match of text.matchAll(/"path"\s+"([^"]+)"/g)) libraries.add(match[1].replace(/\\\\/g, "\\"));
  } catch {}
  // Windows 路径大小写不敏感：vdf 里登记的 D:\Steam 和注册表的 d:\steam 是同一个库，
  // 不去重会把同一个库扫两遍，游戏在列表里重复出现。
  const seen = new Set();
  const paths = [];
  for (const item of libraries) {
    if (!fs.existsSync(path.join(item, "steamapps"))) continue;
    const key = path.resolve(item).toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    paths.push(item);
  }
  librariesCache = { at: now, custom: String(customPath || ""), paths };
  return paths;
}

/** 读 appmanifest_*.acf：appid、显示名、安装目录、StateFlags。 */
export function parseAppManifest(text) {
  const appid = /"appid"\s+"(\d+)"/.exec(text)?.[1] || null;
  const name = /"name"\s+"([^"]*)"/.exec(text)?.[1] || "";
  const installdir = /"installdir"\s+"([^"]*)"/.exec(text)?.[1] || "";
  const stateFlags = Number(/"StateFlags"\s+"(\d+)"/.exec(text)?.[1] || 0);
  return { appid, name, installdir, stateFlags };
}

/** 列出所有已完整安装（StateFlags 含 4）的 Steam 游戏清单。 */
export function listSteamApps(customPath = "") {
  const apps = [];
  for (const library of steamLibraries(customPath)) {
    const steamapps = path.join(library, "steamapps");
    let entries = [];
    try { entries = fs.readdirSync(steamapps); } catch { continue; }
    for (const entry of entries) {
      const match = /^appmanifest_(\d+)\.acf$/i.exec(entry);
      if (!match) continue;
      let text = "";
      try { text = fs.readFileSync(path.join(steamapps, entry), "utf8"); } catch { continue; }
      const manifest = parseAppManifest(text);
      const appid = manifest.appid || match[1];
      if (!manifest.installdir || SKIP_STEAM_DIRS.has(manifest.installdir.toLowerCase())) continue;
      // StateFlags 4 = 完整安装。只下载了一半的目录不当作已安装，避免启动一个空壳。
      if (!(manifest.stateFlags & 4)) continue;
      const gameDir = path.join(steamapps, "common", manifest.installdir);
      if (!fs.existsSync(gameDir)) continue;
      apps.push({ appid, name: manifest.name || manifest.installdir, installdir: manifest.installdir, library, dir: gameDir, source: "steam" });
    }
  }
  return apps;
}

/** 按游戏清单里的 steamFolders / pathHints / 名称，找到对应的 Steam appid 与安装目录。 */
export function findSteamApp(game, customPath = "", apps = null) {
  if (!game) return null;
  const list = Array.isArray(apps) ? apps : listSteamApps(customPath);
  const wanted = [
    ...(game.steamFolders || []),
    ...(game.pathHints || []).map((hint) => baseNameOf(String(hint))),
  ].map((item) => String(item).trim().toLowerCase()).filter(Boolean);
  const name = String(game.name || "").trim().toLowerCase();
  let best = null;
  for (const app of list) {
    const folder = String(app.installdir).toLowerCase();
    const appName = String(app.name).toLowerCase();
    let score = 0;
    if (wanted.includes(folder)) score += 100;
    if (wanted.includes(appName)) score += 60;
    if (name && appName === name) score += 80;
    if (name && appName.includes(name)) score += 20;
    if (game.detectedPath && path.resolve(game.detectedPath).toLowerCase().startsWith(path.resolve(app.dir).toLowerCase())) score += 90;
    if (score > 0 && (!best || score > best.score)) best = { ...app, score };
  }
  return best;
}

/**
 * 用 Steam 客户端启动游戏（非提权路径）。
 * 客户端以管理员跑 TUN 时，直接 spawn 游戏 exe 会让游戏继承管理员权限，
 * Steam 客户端（普通权限）的进程通信被拦，游戏就报
 * "This game requires you to be logged into Steam while playing"。
 * 走 shell 的 steam:// 协议由 Steam 自己拉起游戏，权限与 Steam 一致。
 */
export function launchSteamGame(appid) {
  const id = String(appid || "").trim();
  if (!/^\d+$/.test(id)) throw new Error("Steam appid 无效: " + id);
  const url = "steam://rungameid/" + id;
  const child = spawn("explorer.exe", [url], { detached: true, stdio: "ignore", windowsHide: true });
  child.unref();
  return { appid: id, url, pid: child.pid };
}

/** 用 shell 打开可执行文件（同样避免子进程继承管理员权限）。 */
export function launchDetached(filePath) {
  const child = spawn("explorer.exe", [filePath], { detached: true, stdio: "ignore", windowsHide: true });
  child.unref();
  return { pid: child.pid, path: filePath };
}
