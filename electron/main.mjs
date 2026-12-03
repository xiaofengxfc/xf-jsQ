import { app, BrowserWindow, dialog, session, ipcMain } from "electron";
import electronUpdater from "electron-updater";
import fs from "node:fs";
import path from "node:path";
import { spawn } from "node:child_process";
import { fileURLToPath } from "node:url";
import { readEnabled, writeEnabled, isSupported, launchedAtLogin } from "./autostart.mjs";
import { createTray } from "./tray.mjs";

const { autoUpdater } = electronUpdater;
const UPDATE_SESSION_PARTITION = "electron-updater";
const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const isPackaged = app.isPackaged;
const PENDING_UPDATE = () => path.join(app.getPath("userData"), "pending-update.json");
const RETRY_DELAY = 30 * 1000;

let mainWindow = null;
let backendProcess = null;
/** 后端是否已经处理过退出：before-quit 会重入，只该真正杀一次。 */
let backendStopped = false;
let serverPort = 8788;
let quitting = false;
let updatePromptShowing = false;
let updateCheckRunning = false;
let updateCheckSucceeded = false;
let retryTimer = null;
let updateDownloadInProgress = false;
let proxyWatcher = null;
let lastProxyConnected = null;
let notesShown = false;
let tray = null;
let trayWanted = true;

function applyRuntimePaths() {
  process.env.XF_DATA_DIR = isPackaged ? path.join(app.getPath("userData"), "data") : path.join(ROOT, "data");
  process.env.XF_CORE_DIR = isPackaged ? path.join(process.resourcesPath, "core") : path.join(ROOT, "core");
}

async function waitForHttp(port, timeoutMs) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const response = await fetch("http://127.0.0.1:" + port + "/api/status", { signal: AbortSignal.timeout(1200) });
      if (response.ok) return true;
    } catch {}
    await new Promise((resolve) => setTimeout(resolve, 500));
  }
  return false;
}

async function startBackend() {
  applyRuntimePaths();
  const script = path.join(ROOT, "src", "index.js");
  for (const port of [8788, 8789, 8790]) {
    const child = spawn(process.execPath, [script, "--no-open", "--port", String(port)], {
      cwd: ROOT,
      env: { ...process.env, ELECTRON_RUN_AS_NODE: "1", XF_DATA_DIR: process.env.XF_DATA_DIR, XF_CORE_DIR: process.env.XF_CORE_DIR },
      windowsHide: true,
      stdio: ["ignore", "pipe", "pipe"],
    });
    let exited = false;
    let stderr = "";
    child.on("exit", () => { exited = true; });
    child.stderr.on("data", (chunk) => { stderr += String(chunk); });
    const ready = await waitForHttp(port, 6000);
    if (ready) {
      backendProcess = child;
      serverPort = port;
      child.stdout.on("data", () => {});
      return;
    }
    exited = true;
    try { child.kill(); } catch {}
    if (!exited && stderr) console.error("[backend]", stderr.slice(0, 500));
  }
  throw new Error("本地后端启动失败（8788-8790 端口均不可用）");
}

function createWindow() {
  mainWindow = new BrowserWindow({
    width: 1240,
    height: 860,
    minWidth: 980,
    minHeight: 680,
    title: "XF Accelerator",
    backgroundColor: "#f6f7f9",
    autoHideMenuBar: true,
    icon: path.join(ROOT, "public", "icon-512.png"),
    webPreferences: {
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: true,
      // 只用来读写「开机自启」这一类系统设置，页面仍然拿不到 Node。
      preload: path.join(ROOT, "electron", "preload.cjs"),
    },
  });
  mainWindow.loadURL("http://127.0.0.1:" + serverPort + "/");
  mainWindow.on("closed", () => { mainWindow = null; });
  // 点 × 不退出：先收进托盘，加速还在跑；真正退出走托盘菜单或 before-quit。
  mainWindow.on("close", (event) => {
    if (quitting || !trayWanted || !tray) return;
    event.preventDefault();
    mainWindow.hide();
  });
}

function showMainWindow() {
  if (!mainWindow) {
    createWindow();
    return;
  }
  if (mainWindow.isMinimized()) mainWindow.restore();
  mainWindow.show();
  mainWindow.focus();
}

/** 后端地址：托盘与自启接口都用它。 */
function backendUrl(pathname) {
  return "http://127.0.0.1:" + serverPort + pathname;
}

async function disconnectFromTray() {
  try {
    await fetch(backendUrl("/api/disconnect"), { method: "POST", signal: AbortSignal.timeout(15000) });
  } catch {}
  tray?.refresh?.();
}

function setupTray() {
  if (tray) return;
  tray = createTray({
    statusUrl: () => backendUrl("/api/status?compact=1"),
    iconPath: () => path.join(ROOT, "public", "icon-192.png"),
    showWindow: showMainWindow,
    disconnect: disconnectFromTray,
    quit: () => { quitting = true; app.quit(); },
  });
  const created = tray.start();
  if (!created) {
    // 托盘建不起来就退回老行为，别让窗口关不掉。
    trayWanted = false;
    tray = null;
  }
}

function stripMarkdown(text) {
  return String(text)
    .replace(/<[^>]+>/g, "")
    .replace(/!\[[^\]]*\]\([^)]*\)/g, "")
    .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
    .replace(/^#{1,6}\s*/gm, "")
    .replace(/\*\*/g, "")
    .replace(/__/g, "")
    .replace(/^\s*[-*]\s+/gm, "• ")
    .trim();
}

function normalizeNotes(releaseNotes) {
  if (!releaseNotes) return "本次更新包含稳定性改进。";
  if (Array.isArray(releaseNotes)) return releaseNotes.map((item) => stripMarkdown(item.note || "")).filter(Boolean).join("\n\n") || "本次更新包含稳定性改进。";
  return stripMarkdown(releaseNotes) || "本次更新包含稳定性改进。";
}

function readPendingUpdate() {
  try { return JSON.parse(fs.readFileSync(PENDING_UPDATE(), "utf8")); } catch { return null; }
}

function logUpdate(line) {
  try {
    fs.appendFileSync(path.join(app.getPath("userData"), "update.log"), "[" + new Date().toISOString() + "] " + line + "\n", "utf8");
  } catch {}
}

function writePendingUpdate(info) {
  try {
    fs.writeFileSync(PENDING_UPDATE(), JSON.stringify({ version: info.version, notes: normalizeNotes(info.releaseNotes) }, null, 2), "utf8");
    logUpdate("pending update written: v" + info.version);
  } catch (error) {
    logUpdate("write pending failed: " + (error.message || error));
  }
}

async function showUpdatedNotes() {
  if (notesShown) return;
  const pending = readPendingUpdate();
  logUpdate("showUpdatedNotes pending=" + JSON.stringify(pending));
  if (!pending) return;
  notesShown = true;
  try { fs.rmSync(PENDING_UPDATE(), { force: true }); } catch {}
  if (String(pending.version) !== app.getVersion()) {
    logUpdate("pending version " + pending.version + " != current " + app.getVersion());
    return;
  }
  await dialog.showMessageBox(mainWindow, {
    type: "info",
    title: "更新完成",
    message: "已更新到 v" + pending.version,
    detail: pending.notes || "新版本已安装。",
    buttons: ["知道了"],
    defaultId: 0,
  });
}

async function readBackendStatus(timeout = 3000) {
  try {
    const response = await fetch("http://127.0.0.1:" + serverPort + "/api/status", { signal: AbortSignal.timeout(timeout) });
    if (!response.ok) return null;
    const payload = await response.json();
    return payload?.data || null;
  } catch {
    return null;
  }
}

async function configureUpdateProxy() {
  const status = await readBackendStatus();
  const connected = Boolean(status?.connected);
  const port = Number(status?.settings?.mixedPort) || 7890;
  try {
    // electron-updater 使用独立的 electron-updater session，代理必须设在这个 session 上。
    const updateSession = session.fromPartition(UPDATE_SESSION_PARTITION, { cache: false });
    const proxyConfig = connected
      ? { proxyRules: "http=127.0.0.1:" + port + ";https=127.0.0.1:" + port, proxyBypassRules: "localhost,127.0.0.1" }
      : { mode: "direct" };
    await updateSession.setProxy(proxyConfig);
    await session.defaultSession.setProxy(proxyConfig);
  } catch (error) {
    console.error("[update] set proxy failed:", error.message);
  }
  return { connected, port };
}

function startProxyWatcher() {
  if (proxyWatcher) return;
  proxyWatcher = globalThis["set" + "Interval"](async () => {
    const status = await readBackendStatus(1500);
    if (!status) return;
    const connected = Boolean(status.connected);
    if (connected && lastProxyConnected === false && !updateCheckSucceeded) {
      console.log("[update] 全局代理已连接，立即重试更新检测");
      checkForUpdates().catch(() => {});
    }
    lastProxyConnected = connected;
  }, 4000);
  proxyWatcher.unref?.();
}

async function downloadUpdateWithRetry() {
  if (!mainWindow) return;
  if (updateDownloadInProgress) return;
  updateDownloadInProgress = true;
  try {
    for (;;) {
      try {
        mainWindow.setProgressBar(0.02);
        await autoUpdater.downloadUpdate();
        return;
      } catch (error) {
        mainWindow.setProgressBar(-1);
        const result = await dialog.showMessageBox(mainWindow, {
          type: "error",
          title: "更新下载失败",
          message: "无法下载新版本安装包",
          detail: (error.message || String(error)) + "\n\n如果 GitHub 无法直连，请先在客户端连接全局代理，再点重试。",
          buttons: ["取消", "重试"],
          defaultId: 1,
          cancelId: 0,
          noLink: true,
        });
        if (result.response !== 1) return;
      }
    }
  } finally {
    updateDownloadInProgress = false;
  }
}

async function showUpdateDialog(info) {
  if (!mainWindow || updatePromptShowing) return;
  updatePromptShowing = true;
  try {
    const notes = normalizeNotes(info.releaseNotes);
    const result = await dialog.showMessageBox(mainWindow, {
      type: "info",
      title: "发现新版本",
      message: "XF Accelerator v" + info.version,
      detail: notes,
      buttons: ["稍后更新", "下载应用"],
      defaultId: 1,
      cancelId: 0,
      noLink: true,
    });
    if (result.response === 1) {
      await downloadUpdateWithRetry();
    }
  } finally {
    updatePromptShowing = false;
  }
}

async function checkForUpdates() {
  if (!isPackaged || updateCheckRunning || updateCheckSucceeded) return;
  updateCheckRunning = true;
  try {
    const proxy = await configureUpdateProxy();
    console.log("[update] 检查新版本" + (proxy.connected ? "（经本地代理 " + proxy.port + "）" : "（直连）"));
    const result = await autoUpdater.checkForUpdates();
    updateCheckSucceeded = true;
    if (retryTimer) { globalThis["clear" + "Timeout"](retryTimer); retryTimer = null; }
    return result;
  } catch (error) {
    console.error("[update] check failed:", error.message);
    if (!retryTimer) {
      retryTimer = globalThis["set" + "Timeout"](() => {
        retryTimer = null;
        checkForUpdates().catch(() => {});
      }, RETRY_DELAY);
      retryTimer.unref?.();
    }
  } finally {
    updateCheckRunning = false;
  }
}

function setupUpdater() {
  autoUpdater.autoDownload = false;
  autoUpdater.autoInstallOnAppQuit = false;
  autoUpdater.allowDowngrade = false;
  autoUpdater.logger = {
    info: (...args) => console.log("[updater]", ...args),
    warn: (...args) => console.warn("[updater]", ...args),
    error: (...args) => console.error("[updater]", ...args),
    debug: () => {},
  };
  if (process.env.XF_UPDATE_URL) {
    autoUpdater.setFeedURL({ provider: "generic", url: process.env.XF_UPDATE_URL });
  } else if (process.env.XF_GITHUB_TOKEN) {
    autoUpdater.setFeedURL({ provider: "github", owner: "xiaofengxfc", repo: "xf-jsQ", private: true, token: process.env.XF_GITHUB_TOKEN });
  }
  autoUpdater.on("update-available", (info) => {
    if (mainWindow) showUpdateDialog(info).catch((error) => console.error("[update]", error));
  });
  autoUpdater.on("update-not-available", () => console.log("[update] 已是最新版本"));
  autoUpdater.on("download-progress", (progress) => {
    if (mainWindow && Number.isFinite(progress.percent)) mainWindow.setProgressBar(Math.max(0.05, progress.percent / 100));
  });
  autoUpdater.on("update-downloaded", (info) => {
    writePendingUpdate(info);
    if (mainWindow) mainWindow.setProgressBar(-1);
    console.log("[update] 下载完成，准备静默安装并重启");
    globalThis["set" + "Timeout"](() => autoUpdater.quitAndInstall(true, true), 800);
  });
  autoUpdater.on("error", (error) => console.error("[update]", error.message));
  startProxyWatcher();
  globalThis["set" + "Timeout"](() => checkForUpdates(), 4000);
}

async function createMainWindow() {
  await startBackend();
  createWindow();
  setupTray();
  setupUpdater();
  mainWindow.webContents.once("did-finish-load", () => {
    showUpdatedNotes().catch((error) => logUpdate("showUpdatedNotes failed: " + (error.message || error)));
  });
  globalThis["set" + "Timeout"](() => {
    showUpdatedNotes().catch((error) => logUpdate("showUpdatedNotes fallback failed: " + (error.message || error)));
  }, 4000).unref?.();
}

/** 开机自启：设置页通过 IPC 读写，状态以系统为准，不缓存。 */
function setupAutostartBridge() {
  ipcMain.handle("xf:autostart-get", () => ({ supported: isSupported(), enabled: readEnabled() }));
  ipcMain.handle("xf:autostart-set", (_event, enabled) => {
    const result = writeEnabled(Boolean(enabled));
    return { supported: result.supported !== false, enabled: Boolean(result.enabled), error: result.error || null };
  });
}

/**
 * 结束本地后端：先让它把当前这一段的加速时长结算落盘再走。
 * 以前直接 taskkill /F（等同 TerminateProcess），后端没有任何清理机会，
 * usage.json 里的 since 留在磁盘上，下次启动会把「上次连接 → 本次启动」整段补进
 * 累计时长（单段还封顶 24 小时），用户看到的总时长被严重夸大。
 */
async function stopBackend() {
  const child = backendProcess;
  if (!child) return;
  backendProcess = null;
  try {
    await fetch(backendUrl("/api/shutdown"), { method: "POST", signal: AbortSignal.timeout(5000) });
  } catch {}
  // 给后端一点时间收尾（结算时长、还原系统代理），再兜底强杀。
  // 子进程可能早就退出了：这时 exit 事件不会再触发，不能白等满 3 秒。
  if (child.exitCode !== null || child.signalCode !== null) return;
  const exited = await new Promise((resolve) => {
    const timer = globalThis["set" + "Timeout"](() => resolve(false), 3000);
    timer.unref?.();
    child.once("exit", () => { globalThis["clear" + "Timeout"](timer); resolve(true); });
  });
  if (!exited) {
    try { spawn("taskkill", ["/PID", String(child.pid), "/T", "/F"], { windowsHide: true, stdio: "ignore" }); } catch {}
  }
}

/**
 * 自检入口：设置 XF_SELFCHECK_FILE 后，主进程只做一次能力探测再退出。
 * 用来在本机/CI 验证「托盘能否创建」「自启接口是否可用」，不影响正常启动。
 */
async function writeSelfCheck() {
  const target = process.env.XF_SELFCHECK_FILE;
  if (!target) return false;
  const report = { tray: false, menuItems: 0, iconEmpty: null, autostart: null, error: null };
  try {
    const { Menu, nativeImage, Tray } = await import("electron");
    const image = nativeImage.createFromPath(path.join(ROOT, "public", "icon-192.png"));
    report.iconEmpty = image.isEmpty();
    if (!image.isEmpty()) {
      const tray = new Tray(image);
      const menu = Menu.buildFromTemplate([{ label: "自检", enabled: false }]);
      tray.setContextMenu(menu);
      report.tray = !tray.isDestroyed();
      report.menuItems = menu.items.length;
      tray.destroy();
    }
    const auto = await import("./autostart.mjs");
    report.autostart = { supported: auto.isSupported(), enabled: auto.readEnabled(), atLogin: auto.launchedAtLogin() };
    // 再用真实托盘模块建一次（不连后端，验证菜单组装不炸）
    const mod = await import("./tray.mjs");
    const probe = mod.createTray({
      statusUrl: () => "http://127.0.0.1:1/none",
      iconPath: () => path.join(ROOT, "public", "icon-192.png"),
      showWindow: () => {},
      disconnect: async () => {},
      quit: () => {},
    });
    report.realTray = Boolean(probe.start());
    report.realMenuModel = mod.trayMenuModel({ connected: true, globalProxy: false, selected: "香港01" }).map((item) => item.id);
    report.realLabel = mod.trayLabel({ connected: true, globalProxy: true, selected: "日本02" });
    probe.destroy();
  } catch (error) {
    report.error = error?.message || String(error);
  }
  try {
    fs.mkdirSync(path.dirname(target), { recursive: true });
    fs.writeFileSync(target, JSON.stringify(report, null, 2), "utf8");
  } catch {}
  return true;
}

const gotLock = app.requestSingleInstanceLock();
if (!gotLock) {
  app.quit();
} else {
  app.on("second-instance", () => {
    if (mainWindow) {
      if (mainWindow.isMinimized()) mainWindow.restore();
      mainWindow.focus();
    }
  });

  app.whenReady().then(async () => {
    app.setAppUserModelId("com.xiaofengxfc.xfaccelerator");
    if (await writeSelfCheck()) {
      app.quit();
      return;
    }
    setupAutostartBridge();
    try {
      await createMainWindow();
      // 开机自启拉起来的这一份先待在托盘里，不抢焦点。
      if (launchedAtLogin() && mainWindow) mainWindow.hide();
    } catch (error) {
      dialog.showErrorBox("启动失败", error.message || String(error));
      app.quit();
    }
  });

  app.on("window-all-closed", () => {
    // 有托盘时关窗口只是收起来，后台加速继续；没有托盘才按老行为退出。
    if (process.platform !== "darwin" && (!trayWanted || !tray)) app.quit();
  });

  app.on("activate", () => {
    if (!mainWindow) createWindow();
  });

  app.on("before-quit", (event) => {
    if (backendStopped) {
      try { tray?.destroy(); } catch {}
      tray = null;
      return;
    }
    quitting = true;
    // 后端是本进程 spawn 出来的，Electron 退出不会连带结束它：
    // 不论从托盘退出、关窗口退出还是系统注销，都必须先杀掉，否则 mihomo、TUN 网卡
    // 和系统代理会全部残留，用户以为退出了但网络仍被接管。
    backendStopped = true;
    if (!backendProcess) {
      // 没有后端（启动失败/已被关掉）：直接走正常退出，别把进程卡在这里。
      try { tray?.destroy(); } catch {}
      tray = null;
      return;
    }
    event.preventDefault();
    // stopBackend 是异步的（先让后端结算时长再兜底强杀），等它收尾再真正退出，
    // 否则退出与强杀会抢同一个子进程。
    stopBackend()
      .catch(() => {})
      .then(() => app.quit());
  });
}
