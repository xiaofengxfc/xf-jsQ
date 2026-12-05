import { app, BrowserWindow, dialog, session, ipcMain, shell } from "electron";
import electronUpdater from "electron-updater";
import fs from "node:fs";
import path from "node:path";
import { spawn } from "node:child_process";
import { fileURLToPath } from "node:url";
import { readEnabled, writeEnabled, isSupported, launchedAtLogin } from "./autostart.mjs";
import { createTray } from "./tray.mjs";
import { changelogItems, formatReleaseDate, normalizeNotes, updateDialogDetail } from "./update-notes.mjs";

const { autoUpdater } = electronUpdater;
const UPDATE_SESSION_PARTITION = "electron-updater";
const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const isPackaged = app.isPackaged;
const PENDING_UPDATE = () => path.join(app.getPath("userData"), "pending-update.json");
const RETRY_DELAY = 30 * 1000;
const RELEASE_PAGE = "https://github.com/xiaofengxfc/xf-jsQ/releases/latest";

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
      // 端口通了不等于它就是我们的后端：/api/status 必须带上版本号才算认领，
      // 否则别人占着这个端口时窗口会加载到一个陌生的服务上。
      const payload = response.ok ? await response.json().catch(() => null) : null;
      if (payload?.ok && payload?.data?.version) return true;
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
    let stderr = "";
    child.stderr.on("data", (chunk) => { stderr += String(chunk); });
    const ready = await waitForHttp(port, 6000);
    if (ready) {
      backendProcess = child;
      serverPort = port;
      child.stdout.on("data", () => {});
      return;
    }
    try { child.kill(); } catch {}
    // 后端没起来时把它的报错打出来，否则用户只看到「启动失败」，日志里什么都没有。
    if (stderr.trim()) console.error("[backend:" + port + "]", stderr.trim().slice(0, 500));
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

/**
 * 更新状态：主进程是唯一权威（electron-updater 跑在这里），
 * 「更新」页通过 IPC 读取它，检测到新版本时的弹窗也从这里取版本与更新日志。
 */
const updateState = {
  supported: isPackaged,
  stage: "idle",
  currentVersion: app.getVersion(),
  latestVersion: "",
  releaseDate: "",
  notes: [],
  notesText: "",
  size: 0,
  percent: 0,
  error: null,
  checkedAt: null,
};
/** 本次检查是用户从「更新」页手动点的：结果页里已经能看到日志，不再弹原生弹窗。 */
let manualCheck = false;
/** 已经弹过提示的版本：同一个版本不重复打扰。 */
let promptedVersion = "";

function updateSnapshot() {
  return { ...updateState, percent: Math.max(0, Math.min(100, Math.round(Number(updateState.percent) || 0))) };
}

function publishUpdateState() {
  if (!mainWindow || mainWindow.isDestroyed()) return;
  try { mainWindow.webContents.send("xf:update", updateSnapshot()); } catch {}
}

function applyAvailableInfo(info) {
  updateState.latestVersion = String(info?.version || "");
  updateState.releaseDate = formatReleaseDate(info?.releaseDate) || "";
  updateState.notes = changelogItems(info?.releaseNotes);
  updateState.notesText = normalizeNotes(info?.releaseNotes);
  updateState.size = Number(info?.files?.[0]?.size) || Number(info?.size) || 0;
  updateState.error = null;
  updateState.stage = "available";
  publishUpdateState();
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

async function downloadUpdateWithRetry({ autoInstall = false } = {}) {
  if (!mainWindow) return updateSnapshot();
  if (updateDownloadInProgress) return updateSnapshot();
  updateDownloadInProgress = true;
  updateState.stage = "downloading";
  updateState.percent = 0;
  updateState.error = null;
  publishUpdateState();
  try {
    for (;;) {
      try {
        mainWindow.setProgressBar(0.02);
        await autoUpdater.downloadUpdate();
        return updateSnapshot();
      } catch (error) {
        mainWindow.setProgressBar(-1);
        updateState.stage = "error";
        updateState.error = error.message || String(error);
        publishUpdateState();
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
        if (result.response !== 1) {
          // 退回"可下载"，用户还能从「更新」页再来一次。
          updateState.stage = updateState.latestVersion ? "available" : "error";
          publishUpdateState();
          return updateSnapshot();
        }
        updateState.stage = "downloading";
        updateState.error = null;
        publishUpdateState();
      }
    }
  } finally {
    updateDownloadInProgress = false;
    if (autoInstall && updateState.stage === "downloaded") {
      console.log("[update] 下载完成，准备静默安装并重启");
      globalThis["set" + "Timeout"](() => autoUpdater.quitAndInstall(true, true), 800);
    }
  }
}

/**
 * 检测到新版本时的弹窗：正文直接写出这个版本改了什么。
 * 只在自动检查时弹；用户从「更新」页手动检查时结果就在页面上，不再盖一层对话框。
 */
async function showUpdateDialog(info) {
  if (!mainWindow || updatePromptShowing) return;
  updatePromptShowing = true;
  promptedVersion = String(info?.version || "");
  try {
    const result = await dialog.showMessageBox(mainWindow, {
      type: "info",
      title: "发现新版本 v" + (info?.version || ""),
      message: "XF Accelerator v" + (updateState.currentVersion || "") + " → v" + (info?.version || ""),
      detail: updateDialogDetail({
        version: info?.version,
        releaseDate: info?.releaseDate,
        releaseNotes: info?.releaseNotes,
        items: updateState.notes,
        size: updateState.size,
      }),
      buttons: ["稍后更新", "下载更新"],
      defaultId: 1,
      cancelId: 0,
      noLink: true,
    });
    if (result.response === 1) await downloadUpdateWithRetry({ autoInstall: true });
  } finally {
    updatePromptShowing = false;
  }
}

async function checkForUpdates({ force = false, manual = false } = {}) {
  if (!isPackaged) {
    updateState.stage = "unsupported";
    updateState.error = "开发模式（未打包）不检查更新，打包安装后才有更新源。";
    publishUpdateState();
    return updateSnapshot();
  }
  if (updateCheckRunning) return updateSnapshot();
  if (updateCheckSucceeded && !force) return updateSnapshot();
  updateCheckRunning = true;
  manualCheck = manual;
  updateState.stage = "checking";
  updateState.error = null;
  publishUpdateState();
  try {
    const proxy = await configureUpdateProxy();
    console.log("[update] 检查新版本" + (proxy.connected ? "（经本地代理 " + proxy.port + "）" : "（直连）"));
    const result = await autoUpdater.checkForUpdates();
    updateCheckSucceeded = true;
    updateState.checkedAt = new Date().toISOString();
    if (retryTimer) { globalThis["clear" + "Timeout"](retryTimer); retryTimer = null; }
    // 结果由 update-available / update-not-available 事件写进状态，这里只兜底。
    if (updateState.stage === "checking") updateState.stage = "current";
    return result;
  } catch (error) {
    console.error("[update] check failed:", error.message);
    updateState.stage = "error";
    updateState.error = error.message || String(error);
    updateState.checkedAt = new Date().toISOString();
    if (!retryTimer) {
      retryTimer = globalThis["set" + "Timeout"](() => {
        retryTimer = null;
        checkForUpdates().catch(() => {});
      }, RETRY_DELAY);
      retryTimer.unref?.();
    }
    return updateSnapshot();
  } finally {
    updateCheckRunning = false;
    manualCheck = false;
    publishUpdateState();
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
    applyAvailableInfo(info);
    logUpdate("update available: v" + info?.version + " notes=" + updateState.notes.length + " 条");
    if (manualCheck) return;
    if (promptedVersion === String(info?.version || "")) return;
    if (!mainWindow) return;
    showUpdateDialog(info).catch((error) => console.error("[update]", error));
  });
  autoUpdater.on("update-not-available", () => {
    console.log("[update] 已是最新版本");
    updateState.stage = "current";
    updateState.latestVersion = updateState.currentVersion;
    updateState.notes = [];
    updateState.notesText = "";
    publishUpdateState();
  });
  autoUpdater.on("download-progress", (progress) => {
    if (mainWindow && Number.isFinite(progress.percent)) mainWindow.setProgressBar(Math.max(0.05, progress.percent / 100));
    if (Number.isFinite(progress?.percent)) {
      updateState.stage = "downloading";
      updateState.percent = progress.percent;
      publishUpdateState();
    }
  });
  autoUpdater.on("update-downloaded", (info) => {
    writePendingUpdate(info);
    if (mainWindow) mainWindow.setProgressBar(-1);
    updateState.stage = "downloaded";
    updateState.percent = 100;
    publishUpdateState();
  });
  autoUpdater.on("error", (error) => {
    console.error("[update]", error.message);
    updateState.stage = "error";
    updateState.error = error.message || String(error);
    publishUpdateState();
  });
  startProxyWatcher();
  globalThis["set" + "Timeout"](() => checkForUpdates(), 4000);
}

/** 「更新」页的桥：检查、下载、安装、打开发布页。状态由主进程推给页面。 */
function setupUpdateBridge() {
  ipcMain.handle("xf:update-state", () => updateSnapshot());
  ipcMain.handle("xf:update-check", async () => {
    await checkForUpdates({ force: true, manual: true });
    return updateSnapshot();
  });
  ipcMain.handle("xf:update-download", async () => {
    if (!updateState.latestVersion) {
      return { ...updateSnapshot(), error: "请先检查更新" };
    }
    await downloadUpdateWithRetry({ autoInstall: false });
    return updateSnapshot();
  });
  ipcMain.handle("xf:update-install", () => {
    if (updateState.stage !== "downloaded") {
      return { ...updateSnapshot(), error: "安装包还没下载完成" };
    }
    logUpdate("install requested, quitting to run installer");
    setImmediate(() => autoUpdater.quitAndInstall(true, true));
    return updateSnapshot();
  });
  ipcMain.handle("xf:update-open-release", () => {
    shell.openExternal(RELEASE_PAGE).catch((error) => console.error("[update] open release failed:", error.message));
    return { ok: true };
  });
  ipcMain.handle("xf:app-version", () => ({ version: app.getVersion(), packaged: isPackaged }));
}

async function createMainWindow() {
  await startBackend();
  createWindow();
  setupTray();
  setupUpdater();
  mainWindow.webContents.once("did-finish-load", () => {
    showUpdatedNotes().catch((error) => logUpdate("showUpdatedNotes failed: " + (error.message || error)));
    publishUpdateState();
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
    setupUpdateBridge();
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
