// 打包脚本用的内核与驱动下载：mihomo、wintun、GeoIP 数据库。
// 只依赖 Node 内置模块，不再引用已删除的旧 Electron 实现（src/core.js）。

import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

export const PROJECT_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const CORE_VERSION = "1.19.34";

const GEOIP_FILE = "geoip.metadb";
const GEOIP_MIN_BYTES = 1000000;
const GEOIP_TIMEOUT_MS = 15000;
const GEOIP_STAGGER_MS = 1500;
// 加速器自己的出口还没建立，GitHub 在国内基本连不上：国内能直连的镜像排在前面。
const GEOIP_URLS = [
  "https://fastly.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@release/geoip.metadb",
  "https://gh-proxy.com/https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/geoip.metadb",
  "https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/geoip.metadb",
  "https://cdn.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@release/geoip.metadb",
];
const MMDB_MARKER = Buffer.from("MaxMind.com", "latin1");

function coreDir() {
  return process.env.XF_CORE_DIR ? path.resolve(process.env.XF_CORE_DIR) : path.join(PROJECT_ROOT, "core");
}

function corePath() {
  const dir = coreDir();
  const candidates = [
    path.join(dir, "mihomo.exe"),
    path.join(dir, "mihomo"),
    path.join(dir, "mihomo-windows-amd64-compatible.exe"),
  ];
  return candidates.find((candidate) => fs.existsSync(candidate)) || null;
}

function findMihomoExe(rootDir) {
  const queue = [rootDir];
  while (queue.length > 0) {
    const current = queue.shift();
    let entries;
    try {
      entries = fs.readdirSync(current);
    } catch {
      continue;
    }
    for (const name of entries) {
      const full = path.join(current, name);
      let stat;
      try {
        stat = fs.statSync(full);
      } catch {
        continue;
      }
      if (stat.isDirectory()) {
        queue.push(full);
      } else if (stat.isFile() && /^mihomo.*\.exe$/i.test(name)) {
        return full;
      }
    }
  }
  return null;
}

/** 压缩包里的层级随版本变，按文件名找，优先 64 位那份。 */
function findWintunDll(rootDir) {
  const found = [];
  const queue = [rootDir];
  while (queue.length > 0) {
    const current = queue.shift();
    let entries;
    try {
      entries = fs.readdirSync(current);
    } catch {
      continue;
    }
    for (const name of entries) {
      const full = path.join(current, name);
      let stat;
      try {
        stat = fs.statSync(full);
      } catch {
        continue;
      }
      if (stat.isDirectory()) queue.push(full);
      else if (stat.isFile() && /^wintun\.dll$/i.test(name)) found.push(full);
    }
  }
  return found.find((file) => /(amd64|x64)/i.test(file)) || found[0] || null;
}

export async function ensureCore(log = () => {}) {
  const existing = corePath();
  if (existing) return existing;
  const dir = coreDir();
  fs.mkdirSync(dir, { recursive: true });
  const zipPath = path.join(dir, "mihomo.zip");
  const url = "https://github.com/MetaCubeX/mihomo/releases/download/v" + CORE_VERSION + "/mihomo-windows-amd64-compatible-v" + CORE_VERSION + ".zip";
  log("下载 mihomo 内核: " + url);
  const response = await fetch(url, { signal: AbortSignal.timeout(300000) });
  if (!response.ok) throw new Error("内核下载失败: HTTP " + response.status);
  fs.writeFileSync(zipPath, Buffer.from(await response.arrayBuffer()));
  const tarResult = spawnSync("tar", ["-xf", zipPath, "-C", dir], { encoding: "utf8", windowsHide: true, timeout: 120000 });
  let downloaded = tarResult.status === 0 ? findMihomoExe(dir) : null;
  if (!downloaded) {
    const archiveResult = spawnSync("powershell", ["-NoProfile", "-Command", "Expand-Archive -LiteralPath '" + zipPath + "' -DestinationPath '" + dir + "' -Force"], { encoding: "utf8", windowsHide: true, timeout: 120000 });
    if (archiveResult.status !== 0) throw new Error("内核解压失败: " + (archiveResult.stderr || archiveResult.stdout || tarResult.stderr || tarResult.stdout));
    downloaded = findMihomoExe(dir);
  }
  if (!downloaded) {
    let listing = "";
    try {
      listing = fs.readdirSync(dir, { recursive: true }).slice(0, 40).join(" | ");
    } catch {}
    throw new Error("内核解压后没有找到 mihomo.exe" + (listing ? "（目录内容: " + listing + "）" : ""));
  }
  const target = path.join(dir, "mihomo.exe");
  if (downloaded !== target) fs.copyFileSync(downloaded, target);
  fs.rmSync(zipPath, { force: true });
  return target;
}

/** metadb/mmdb 的元数据标记在文件尾部：用它确认下来的是数据库，而不是镜像返回的错误页。 */
function isGeoDatabase(buffer) {
  if (!buffer || buffer.length < GEOIP_MIN_BYTES) return false;
  const tail = buffer.length > 512 ? buffer.subarray(buffer.length - 512) : buffer;
  return tail.includes(MMDB_MARKER);
}

/** 只读尾部 512 字节就能判断已有文件是不是好的，不必每次把 8MB 读进内存。 */
function geoFileLooksValid(file) {
  try {
    const size = fs.statSync(file).size;
    if (size < GEOIP_MIN_BYTES) return false;
    const length = Math.min(512, size);
    const tail = Buffer.alloc(length);
    const fd = fs.openSync(file, "r");
    try {
      fs.readSync(fd, tail, 0, length, size - length);
    } finally {
      fs.closeSync(fd);
    }
    return tail.includes(MMDB_MARKER);
  } catch {
    return false;
  }
}

async function fetchGeoDatabase(url, signal) {
  const response = await fetch(url, { signal });
  if (!response.ok) throw new Error("HTTP " + response.status);
  const buffer = Buffer.from(await response.arrayBuffer());
  if (!isGeoDatabase(buffer)) throw new Error("下载内容不是有效的 GeoIP 数据库");
  return { url, buffer };
}

/**
 * 错开启动镜像，谁先拿到有效文件用谁。
 * 全部并发会让 4 个连接互相抢带宽（实测从 1.4 秒变成 11 秒）；
 * 纯串行又会在被墙的镜像上白等。这里给每个镜像一个错开时间，前一个失败立刻补下一个。
 */
function downloadFirstGeo(urls, signal, onError) {
  return new Promise((resolve, reject) => {
    let launched = 0;
    let failed = 0;
    let done = false;
    let timer = null;
    const finish = (error, result) => {
      if (done) return;
      done = true;
      if (timer) clearInterval(timer);
      if (error) reject(error);
      else resolve(result);
    };
    const launch = () => {
      if (done || launched >= urls.length) return;
      const url = urls[launched++];
      fetchGeoDatabase(url, signal).then(
        (result) => finish(null, result),
        (error) => {
          if (done) return;
          onError(url, error);
          failed += 1;
          if (failed >= urls.length) finish(new Error("所有镜像都下载失败"));
          else launch();
        },
      );
    };
    timer = setInterval(launch, GEOIP_STAGGER_MS);
    launch();
  });
}

/** 下载 GeoIP 数据库，返回落盘路径；失败抛错，由调用方决定是否降级。 */
export async function ensureGeoData(dataDir = path.join(PROJECT_ROOT, "data"), log = () => {}) {
  const target = path.join(dataDir, GEOIP_FILE);
  if (geoFileLooksValid(target)) return target;
  if (fs.existsSync(target)) log("GeoIP 数据库文件不完整，重新下载");
  fs.mkdirSync(dataDir, { recursive: true });
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), GEOIP_TIMEOUT_MS);
  let picked = null;
  try {
    picked = await downloadFirstGeo(GEOIP_URLS, controller.signal, (url, error) => {
      log("GeoIP 镜像不可用: " + url + "（" + (error.message || error.name) + "）");
    });
    log("下载 GeoIP 数据库: " + picked.url);
  } catch {
    throw new Error(controller.signal.aborted ? "镜像 " + Math.round(GEOIP_TIMEOUT_MS / 1000) + " 秒内都没有响应" : "所有镜像都下载失败");
  } finally {
    clearTimeout(timer);
    controller.abort();
  }
  const part = target + ".part";
  try {
    // 先写 .part 再改名：直接写目标文件时，写一半失败会留下半个库，内核读它直接起不来。
    fs.writeFileSync(part, picked.buffer);
    try {
      fs.renameSync(part, target);
    } catch {
      // Windows 上覆盖被内核占着的旧文件会失败，先删再改名。
      fs.rmSync(target, { force: true });
      fs.renameSync(part, target);
    }
  } catch (error) {
    fs.rmSync(part, { force: true });
    throw error;
  }
  log("GeoIP 数据库就绪");
  return target;
}

export async function ensureWintun(log = () => {}) {
  const dir = coreDir();
  const target = path.join(dir, "wintun.dll");
  if (fs.existsSync(target)) return target;
  const zipPath = path.join(dir, "wintun.zip");
  const extractDir = path.join(dir, "wintun-temp");
  log("下载 Wintun 驱动（TUN 模式需要）");
  const response = await fetch("https://www.wintun.net/builds/wintun-0.14.1.zip", { signal: AbortSignal.timeout(180000) });
  if (!response.ok) throw new Error("Wintun 下载失败: HTTP " + response.status);
  fs.writeFileSync(zipPath, Buffer.from(await response.arrayBuffer()));
  fs.rmSync(extractDir, { recursive: true, force: true });
  fs.mkdirSync(extractDir, { recursive: true });
  // 先走 tar（Windows 自带 bsdtar，能解 zip）：CI 上 PowerShell 的 Expand-Archive
  // 会返回 0 却一个文件都没解出来，安装包于是缺 wintun.dll。
  spawnSync("tar", ["-xf", zipPath, "-C", extractDir], { encoding: "utf8", windowsHide: true, timeout: 120000 });
  let source = findWintunDll(extractDir);
  if (!source) {
    const result = spawnSync("powershell", ["-NoProfile", "-Command", "Expand-Archive -LiteralPath '" + zipPath + "' -DestinationPath '" + extractDir + "' -Force"], { encoding: "utf8", windowsHide: true, timeout: 120000 });
    if (result.status !== 0) throw new Error("Wintun 解压失败: " + (result.stderr || result.stdout));
    source = findWintunDll(extractDir);
  }
  if (!source) {
    let listing = "";
    try {
      listing = fs.readdirSync(extractDir, { recursive: true }).slice(0, 40).join(" | ");
    } catch {}
    throw new Error("Wintun 压缩包结构异常" + (listing ? "（解压内容: " + listing + "）" : ""));
  }
  fs.copyFileSync(source, target);
  fs.rmSync(zipPath, { force: true });
  fs.rmSync(extractDir, { recursive: true, force: true });
  log("Wintun 驱动就绪");
  return target;
}
