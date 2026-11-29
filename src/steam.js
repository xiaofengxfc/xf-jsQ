import fs from "node:fs";
import path from "node:path";
import { spawn, spawnSync } from "node:child_process";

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
  const child = spawn(info.steamExe, [], {
    cwd: info.steamPath,
    detached: true,
    stdio: "ignore",
    windowsHide: false,
  });
  child.unref();
  return { pid: child.pid, path: info.steamExe };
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
