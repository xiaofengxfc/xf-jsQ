import { spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import YAML from "yaml";
import { appendWithRotation } from "./log-rotate.js";

export const PROJECT_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const CORE_VERSION = "1.19.34";

let adminCache = null;

export function isAdmin() {
  if (adminCache !== null) return adminCache;
  const result = spawnSync(
    "powershell",
    ["-NoProfile", "-NonInteractive", "-Command", "([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)"],
    { encoding: "utf8", windowsHide: true, timeout: 15000 }
  );
  adminCache = String(result.stdout || "").trim().toLowerCase() === "true";
  return adminCache;
}

export function coreDir() {
  return process.env.XF_CORE_DIR ? path.resolve(process.env.XF_CORE_DIR) : path.join(PROJECT_ROOT, "core");
}

export function corePath() {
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

export async function ensureGeoData(dataDir = path.join(PROJECT_ROOT, "data"), log = () => {}) {
  const target = path.join(dataDir, "geoip.metadb");
  try {
    if (fs.existsSync(target) && fs.statSync(target).size > 1000000) return target;
  } catch {}
  fs.mkdirSync(dataDir, { recursive: true });
  const urls = [
    "https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/geoip.metadb",
    "https://cdn.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@release/geoip.metadb",
  ];
  for (const url of urls) {
    try {
      log("下载 GeoIP 数据库: " + url);
      const response = await fetch(url, { signal: AbortSignal.timeout(180000) });
      if (!response.ok) throw new Error("HTTP " + response.status);
      fs.writeFileSync(target, Buffer.from(await response.arrayBuffer()));
      log("GeoIP 数据库就绪");
      return target;
    } catch (error) {
      log("GeoIP 下载失败: " + error.message);
    }
  }
  throw new Error("GeoIP 数据库下载失败，请手动下载 geoip.metadb 放到 data 目录");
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
  const result = spawnSync("powershell", ["-NoProfile", "-Command", "Expand-Archive -LiteralPath '" + zipPath + "' -DestinationPath '" + extractDir + "' -Force"], { encoding: "utf8", windowsHide: true, timeout: 120000 });
  if (result.status !== 0) throw new Error("Wintun 解压失败: " + (result.stderr || result.stdout));
  const source = path.join(extractDir, "wintun", "bin", "amd64", "wintun.dll");
  if (!fs.existsSync(source)) throw new Error("Wintun 压缩包结构异常");
  fs.copyFileSync(source, target);
  fs.rmSync(zipPath, { force: true });
  fs.rmSync(extractDir, { recursive: true, force: true });
  log("Wintun 驱动就绪");
  return target;
}

export class MihomoCore {
  constructor(options = {}) {
    this.dataDir = options.dataDir || path.join(PROJECT_ROOT, "data");
    this.exe = options.exe || corePath();
    this.child = null;
    this.port = 9090;
    this.secret = "";
    this.logs = [];
    this.startedAt = null;
    this.mode = null;
    this.configPath = null;
    /** 主动停止中：退出事件不能当成"内核崩溃"。 */
    this.stopping = false;
    /** 内核意外退出回调（上层据此自动重启）。 */
    this.onExit = null;
    fs.mkdirSync(this.dataDir, { recursive: true });
  }

  get running() {
    return Boolean(this.child && this.child.exitCode === null && !this.child.killed);
  }

  get pid() {
    return this.child?.pid || null;
  }

  pushLog(line, level = "core") {
    let text = String(line).trimEnd();
    const match = text.match(/level=(\w+)\s+msg="(.*)"$/);
    if (match) text = "[" + match[1] + "] " + match[2];
    const entry = { time: new Date().toISOString(), level, line: text };
    if (!entry.line) return;
    this.logs.push(entry);
    if (this.logs.length > 600) this.logs.splice(0, this.logs.length - 600);
    // 内核原生日志很啰嗦（几小时就能到几十 MB）：超过上限就轮转，只留一份历史。
    // 只用一个写入器：以前这里既写 logStream 又调 appendWithRotation，两个都追加同一个
    // core.log，每条日志落两遍，体积翻倍、8MB 轮转阈值实际只剩 4MB。
    appendWithRotation(path.join(this.dataDir, "core.log"), "[" + entry.time + "] " + entry.line + "\n");
  }

  async start(config, options = {}) {
    if (!this.exe || !fs.existsSync(this.exe)) {
      this.exe = await ensureCore((line) => this.pushLog(line, "info"));
    }
    if (options.mode === "tun" && !isAdmin()) {
      const error = new Error("TUN 模式需要管理员权限，请用「管理员启动」重新打开控制台");
      error.code = "ELEVATION_REQUIRED";
      throw error;
    }
    await ensureGeoData(this.dataDir, (line) => this.pushLog(line, "info"));
    if (options.mode === "tun") await ensureWintun((line) => this.pushLog(line, "info"));
    await this.stop();
    // 上一次异常退出可能留下没被回收的内核进程：它占着端口，新内核就会绑定失败，
    // 而对外只表现为"等待 API 超时"，用户看到的则是连上了却打不开网页。
    const survivors = await this.reapStaleCores();
    // DNS 端口被占用时换一个，不必因此让整个连接失败。
    if (config.dns) {
      const wanted = Number(String(config.dns.listen || "").split(":")[1]) || 1053;
      const free = this.pickFreePort([wanted, 1054, 1055, 1056, 1057, 1058]);
      if (free !== wanted) {
        const host = String(config.dns.listen || "").split(":")[0] || "127.0.0.1";
        config.dns.listen = host + ":" + free;
        this.pushLog("DNS 端口 " + wanted + " 被占用，改用 " + free, "info");
      }
    }
    const mixedWanted = Number(config["mixed-port"]) || 7890;
    const controlWanted = this.controlPortOf(config);
    const busy = this.busyPorts([mixedWanted, controlWanted]);
    if (busy.length) {
      // 端口被占（常见于上次异常退出留下的内核）时自动换端口，
      // 拦住用户连接只会让"系统代理/加速"看起来彻底不可用。
      if (busy.includes(mixedWanted)) {
        const free = this.pickFreePort([mixedWanted, 7891, 7892, 7893, 7894, 7895, 27890, 27891]);
        config["mixed-port"] = free;
        this.pushLog("代理端口 " + mixedWanted + " 被占用，改用 " + free, "info");
      }
      if (busy.includes(controlWanted)) {
        const free = this.pickFreePort([controlWanted, 9091, 9092, 9093, 9094, 29090, 29091]);
        config["external-controller"] = "127.0.0.1:" + free;
        this.pushLog("控制端口 " + controlWanted + " 被占用，改用 " + free, "info");
      }
    }
    this.port = Number(config["external-controller"]?.split(":")[1]) || 9090;
    this.mixedPort = Number(config["mixed-port"]) || 7890;
    this.secret = config.secret || "";
    this.mode = options.mode || "system";
    this.configPath = path.join(this.dataDir, "config.yaml");
    fs.writeFileSync(this.configPath, YAML.stringify(config, { lineWidth: 0 }), "utf8");
    this.pushLog("启动内核: " + this.exe + " (mode=" + this.mode + ")");
    const child = spawn(this.exe, ["-d", this.dataDir, "-f", this.configPath], {
      cwd: PROJECT_ROOT,
      windowsHide: true,
      stdio: ["ignore", "pipe", "pipe"],
    });
    this.child = child;
    this.startedAt = Date.now();
    child.stdout.on("data", (chunk) => String(chunk).split(/\r?\n/).forEach((line) => this.pushLog(line)));
    child.stderr.on("data", (chunk) => String(chunk).split(/\r?\n/).forEach((line) => this.pushLog(line, "stderr")));
    child.on("exit", (code, signal) => {
      const intentional = this.stopping;
      this.pushLog("内核退出 code=" + code + " signal=" + signal + (intentional ? "（主动停止）" : ""), code === 0 || intentional ? "info" : "error");
      if (this.child === child) {
        this.child = null;
        this.startedAt = null;
      }
      // 主动断开/换线路时退出是预期行为；否则交给上层自动重启。
      if (!intentional) {
        try { this.onExit?.({ code, signal }); } catch {}
      }
    });
    try {
      await this.waitReady(options.timeout ?? 20000);
    } catch (error) {
      const tail = this.logs.slice(-8).map((item) => item.line).join(" | ");
      await this.stop();
      throw new Error("内核启动失败: " + error.message + (tail ? "（" + tail + "）" : ""));
    }
    this.pushLog("内核就绪，控制端口 127.0.0.1:" + this.port);
    return this;
  }

  controlPortOf(config) {
    return Number(String(config["external-controller"] || "").split(":")[1]) || 9090;
  }

  pickFreePort(candidates) {
    for (const port of candidates) {
      const count = this.busyPorts([port]).length;
      if (!count) return port;
    }
    return candidates[candidates.length - 1];
  }

  busyPorts(ports) {
    const busy = [];
    for (const port of ports) {
      if (!port) continue;
      const result = spawnSync("powershell", [
        "-NoProfile", "-NonInteractive", "-Command",
        "(Get-NetTCPConnection -State Listen -LocalPort " + port + " -ErrorAction SilentlyContinue | Measure-Object).Count",
      ], { encoding: "utf8", windowsHide: true, timeout: 8000 });
      const count = String(result.stdout || "").trim();
      if (count && count !== "0") busy.push(port);
    }
    return busy;
  }

  /**
   * 本程序自己的 mihomo 进程号。
   * 以前按镜像名（IMAGENAME eq mihomo.exe）匹配，会把用户另外装的 Mihomo/Clash 客户端
   * 一起 taskkill /F 掉——那些进程恰好也叫 mihomo.exe。这里改成按可执行文件路径比对本程序
   * 的 core 目录，只动自己拉起来的实例。
   */
  ownCorePids() {
    const exe = String(this.exe || corePath() || "");
    if (!exe) return [];
    // 只认可执行路径与本程序内核一致的那个实例。
    // 先用 CIM（拿得到完整路径，不受 Get-Process 取 Path 时权限不足的影响），
    // 再退回 Get-Process；两条都拿不到路径就什么都不清——按名字清会把用户
    // 另一个 Mihomo/Clash 客户端一起杀掉，残留内核则由端口冲突的自动换端口兜底。
    const wanted = exe.replace(/'/g, "''");
    const scripts = [
      "Get-CimInstance Win32_Process -Filter \"Name='mihomo.exe'\" | Where-Object { $_.ExecutablePath -and $_.ExecutablePath -ieq '" + wanted + "' } | Select-Object -ExpandProperty ProcessId",
      "Get-Process -Name mihomo -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path -ieq '" + wanted + "' } | Select-Object -ExpandProperty Id",
    ];
    for (const script of scripts) {
      const result = spawnSync("powershell", ["-NoProfile", "-NonInteractive", "-Command", script], { encoding: "utf8", windowsHide: true, timeout: 8000 });
      const ids = String(result.stdout || "").split(/\r?\n/).map((line) => line.trim()).filter((line) => /^\d+$/.test(line));
      if (ids.length) return ids;
    }
    return [];
  }

  /**
   * 结束上一次残留的内核进程（只动本程序使用的 mihomo）。
   * 用管理员权限启动过的旧内核，普通权限的 taskkill 会 Access denied：
   * 这时不能假装清理成功，要把进程号返回给上层，给出"请用管理员重启控制台"的提示。
   */
  async reapStaleCores() {
    const pids = this.ownCorePids();
    const alive = pids.filter((pid) => String(this.child?.pid || "") !== pid);
    if (!alive.length) return [];
    this.pushLog("清理残留内核进程: " + alive.join(","), "info");
    for (const pid of alive) {
      spawnSync("taskkill", ["/PID", pid, "/T", "/F"], { windowsHide: true, stdio: "ignore" });
    }
    await new Promise((resolve) => setTimeout(resolve, 600));
    const after = spawnSync("tasklist", ["/FI", "IMAGENAME eq mihomo.exe", "/FO", "CSV", "/NH"], { encoding: "utf8", windowsHide: true, timeout: 8000 });
    const survivors = [...String(after.stdout || "").matchAll(/"(mihomo\.exe)","(\d+)"/gi)].map((m) => m[2]);
    return survivors.filter((pid) => String(this.child?.pid || "") !== pid);
  }

  async waitReady(timeout = 20000) {
    const deadline = Date.now() + timeout;
    let lastError = null;
    while (Date.now() < deadline) {
      if (!this.running) throw new Error("进程已退出");
      try {
        await this.request("/version", { timeout: 2000 });
        return true;
      } catch (error) {
        lastError = error;
        await new Promise((resolve) => setTimeout(resolve, 300));
      }
    }
    throw new Error("等待 API 超时" + (lastError ? ": " + lastError.message : ""));
  }

  async stop() {
    const child = this.child;
    if (!child) return;
    // 标记成主动停止：下面的 taskkill 会触发 exit，不能让它被当成崩溃去自动重启。
    this.stopping = true;
    this.pushLog("停止内核 pid=" + child.pid, "info");
    try {
      spawnSync("taskkill", ["/PID", String(child.pid), "/T", "/F"], { windowsHide: true, stdio: "ignore" });
    } catch {
      try { child.kill("SIGKILL"); } catch {}
    }
    await new Promise((resolve) => {
      if (child.exitCode !== null) return resolve();
      const timer = setTimeout(resolve, 3000);
      child.once("exit", () => { clearTimeout(timer); resolve(); });
    });
    this.child = null;
    this.startedAt = null;
    this.stopping = false;
  }

  async request(endpoint, options = {}) {
    const response = await fetch("http://127.0.0.1:" + this.port + endpoint, {
      method: options.method || "GET",
      headers: {
        Authorization: "Bearer " + this.secret,
        "Content-Type": "application/json",
        ...(options.headers || {}),
      },
      body: options.body ? JSON.stringify(options.body) : undefined,
      signal: AbortSignal.timeout(options.timeout ?? 8000),
    });
    const text = await response.text();
    let payload = null;
    try { payload = text ? JSON.parse(text) : null; } catch { payload = text; }
    if (!response.ok) {
      const message = payload?.message || payload?.error || ("HTTP " + response.status);
      throw new Error(message);
    }
    return payload;
  }

  version() {
    return this.request("/version", { timeout: 3000 });
  }

  proxies() {
    return this.request("/proxies");
  }

  async proxyDelay(name, url, timeout = 3000) {
    const endpoint = "/proxies/" + encodeURIComponent(name) + "/delay?url=" + encodeURIComponent(url) + "&timeout=" + timeout;
    const payload = await this.request(endpoint, { timeout: timeout + 4000 });
    if (!payload || typeof payload.delay !== "number" || payload.delay <= 0) throw new Error("无效延迟");
    return payload.delay;
  }

  async select(group, name) {
    await this.request("/proxies/" + encodeURIComponent(group), { method: "PUT", body: { name } });
  }

  async selection(group) {
    const payload = await this.request("/proxies/" + encodeURIComponent(group), { timeout: 3000 });
    return payload?.now || null;
  }

  async connectionCount() {
    const payload = await this.request("/connections", { timeout: 3000 });
    const list = payload?.connections;
    return Array.isArray(list) ? list.length : 0;
  }

  /** 内核累计收发字节数：两次采样相减就是当前代理上的实际速率。 */
  async trafficTotals() {
    const payload = await this.request("/connections", { timeout: 3000 });
    return {
      download: Number(payload?.downloadTotal) || 0,
      upload: Number(payload?.uploadTotal) || 0,
    };
  }
}
