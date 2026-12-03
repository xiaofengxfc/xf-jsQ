// 已安装游戏的图标兜底：清单里没有封面（不少国内网游/独立客户端）时，
// 直接读 exe 自带的图标，总比首字母色块更像"游戏"。
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import crypto from "node:crypto";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const SCRIPT = path.join(path.dirname(fileURLToPath(import.meta.url)), "..", "scripts", "catalog", "extract-icon.ps1");
const cache = new Map();
// 每次冷启动都起一次 PowerShell 取图标要 400ms 上下，装几款游戏就要等好几秒。
// 结果按「路径 + 文件修改时间」落盘，重启后直接读缓存。
const DATA_DIR = process.env.XF_DATA_DIR ? path.resolve(process.env.XF_DATA_DIR) : path.join(path.dirname(fileURLToPath(import.meta.url)), "..", "data");
const ICON_CACHE_DIR = path.join(DATA_DIR, "icon-cache");

function cacheFile(filePath) {
  try {
    const stat = fs.statSync(filePath);
    const key = crypto.createHash("sha1").update(path.resolve(filePath).toLowerCase() + "|" + stat.size + "|" + Math.round(stat.mtimeMs)).digest("hex");
    return path.join(ICON_CACHE_DIR, key + ".txt");
  } catch {
    return null;
  }
}

function readDisk(filePath) {
  const file = cacheFile(filePath);
  if (!file) return null;
  try { return fs.readFileSync(file, "utf8"); } catch { return null; }
}

function writeDisk(filePath, uri) {
  const file = cacheFile(filePath);
  if (!file) return;
  try {
    fs.mkdirSync(ICON_CACHE_DIR, { recursive: true });
    fs.writeFileSync(file, uri, "utf8");
  } catch {}
}

/** exe 路径 → data:image/png;base64,...（读不到返回空字符串）。内存 + 磁盘两级缓存。 */
export function exeIconDataUri(filePath) {
  const key = String(filePath || "").trim();
  if (!key) return "";
  if (cache.has(key)) return cache.get(key);
  const stored = readDisk(key);
  if (stored !== null) {
    cache.set(key, stored);
    return stored;
  }
  let uri = "";
  try {
    const result = spawnSync("powershell.exe", [
      "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File", SCRIPT, "-Path", key,
    ], { encoding: "utf8", windowsHide: true, timeout: 10000 });
    const base64 = String(result.stdout || "").trim();
    if (base64.length > 100 && /^[A-Za-z0-9+/=]+$/.test(base64)) uri = "data:image/png;base64," + base64;
  } catch {}
  cache.set(key, uri);
  writeDisk(key, uri);
  return uri;
}
