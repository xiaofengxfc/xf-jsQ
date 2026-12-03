// 进程识别：一次取全表，再按「exe 名 / 安装目录」判断游戏有没有在跑。
// 之前是每个进程名起一次 tasklist，进程名对不上就完全识别不到（启动器拉起的游戏就是这样），
// 而且 spawnSync 一次要几百毫秒，连着查几个名字就把主线程占住了。
import { spawnSync } from "node:child_process";
import path from "node:path";

/** 把任意进程写法（带不带 .exe、大小写、完整路径）归一成比较用的名字。 */
export function normalizeProcessName(value) {
  const base = path.win32.basename(String(value || "").trim());
  return base.toLowerCase().replace(/\.exe$/, "");
}

function normalizeDir(value) {
  const text = String(value || "").trim();
  if (!text) return "";
  return path.win32.resolve(text).toLowerCase().replace(/[\\/]+$/, "");
}

/** 进程可执行文件是否在任意一个游戏目录下（含子目录）。 */
export function isUnderDirs(filePath, dirs = []) {
  const file = String(filePath || "").trim().toLowerCase().replace(/\//g, "\\");
  if (!file) return false;
  for (const dir of dirs) {
    const root = normalizeDir(dir);
    if (root && (file === root || file.startsWith(root + "\\"))) return true;
  }
  return false;
}

/**
 * 在进程快照里找属于这个游戏的进程。
 * 命中顺序：exe 名完全匹配 → 进程路径在游戏安装目录下（启动器换名拉起也能命中）。
 */
export function findGameProcess(items, game = {}) {
  const list = Array.isArray(items) ? items : [];
  if (!list.length) return null;
  const names = new Set(
    [...(game.processes || []), ...(game.exeNames || []), game.exeName]
      .map(normalizeProcessName)
      .filter(Boolean)
  );
  for (const item of list) {
    if (names.has(normalizeProcessName(item.name || item.exe || ""))) return item;
  }
  const dirs = game.dirs || game.directories || [];
  if (dirs.length) {
    for (const item of list) {
      if (item.path && isUnderDirs(item.path, dirs)) return item;
    }
  }
  return null;
}

const PS_SNAPSHOT = String.raw`[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
try {
  Get-Process -ErrorAction SilentlyContinue |
    Where-Object { $_.Path } |
    ForEach-Object { [pscustomobject]@{ n = $_.ProcessName; p = $_.Path } } |
    ConvertTo-Json -Compress -Depth 2
} catch { '[]' }
`;

function runPowerShell() {
  const result = spawnSync("powershell", ["-NoProfile", "-NonInteractive", "-Command", PS_SNAPSHOT], {
    encoding: "utf8", windowsHide: true, timeout: 20000,
  });
  return String(result.stdout || "").trim();
}

function runTasklist() {
  const result = spawnSync("tasklist", ["/FO", "CSV", "/NH"], { encoding: "utf8", windowsHide: true, timeout: 8000 });
  return String(result.stdout || "").trim();
}

/** 解析 Get-Process 的 JSON（可能为空、单个对象或数组）。路径拿不到时只保留名字。 */
export function parsePowerShellSnapshot(text) {
  const raw = String(text || "").trim();
  if (!raw) return [];
  let parsed;
  try { parsed = JSON.parse(raw); } catch { return []; }
  const list = Array.isArray(parsed) ? parsed : [parsed];
  return list
    .map((item) => {
      const name = String(item?.n || "").trim();
      if (!name) return null;
      return { name: name.toLowerCase(), exe: name.toLowerCase() + ".exe", path: String(item?.p || "").trim() };
    })
    .filter(Boolean);
}

/** tasklist 兜底：只有名字没有路径，够判断「游戏在不在跑」。 */
export function parseTasklistSnapshot(text) {
  const items = [];
  for (const line of String(text || "").split(/\r?\n/)) {
    const match = line.match(/^"([^"]+)","(\d+)"/);
    if (!match) continue;
    const name = match[1].toLowerCase().replace(/\.exe$/, "");
    items.push({ name, exe: name + ".exe", path: "" });
  }
  return items;
}

let cache = { at: 0, items: [], source: "" };

/**
 * 进程快照。默认缓存 2 秒：状态轮询 2 秒一次，没必要每次重新起 PowerShell。
 * run 参数只为单测注入，正常运行不传。
 */
export function snapshotProcesses(options = {}) {
  const ttl = Number(options.ttl ?? 2000);
  const now = Number(options.now ?? Date.now());
  if (!options.force && cache.items.length && now - cache.at < ttl) return cache.items;

  let items = [];
  let source = "";
  if (options.run) {
    items = options.run();
    source = "injected";
  } else {
    try {
      items = parsePowerShellSnapshot(runPowerShell());
      source = "powershell";
    } catch {
      items = [];
    }
    // 拿不到（PowerShell 被策略限制/超时）就退回 tasklist：名字依然能用来判断游戏在跑。
    if (!items.length) {
      try {
        items = parseTasklistSnapshot(runTasklist());
        source = "tasklist";
      } catch {
        items = [];
      }
    }
  }
  cache = { at: now, items, source };
  return items;
}

export function invalidateProcessCache() {
  cache = { at: 0, items: [], source: "" };
}

export function processSnapshotSource() {
  return cache.source;
}
