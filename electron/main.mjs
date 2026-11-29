import { app, BrowserWindow, dialog, session } from "electron";
import electronUpdater from "electron-updater";
import fs from "node:fs";
import path from "node:path";
import { spawn } from "node:child_process";
import { fileURLToPath } from "node:url";

const { autoUpdater } = electronUpdater;
const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const isPackaged = app.isPackaged;
const PENDING_UPDATE = () => path.join(app.getPath("userData"), "pending-update.json");
const RETRY_DELAY = 30 * 1000;

let mainWindow = null;
let backendProcess = null;
let serverPort = 8788;
let quitting = false;
let updatePromptShowing = false;
let updateCheckRunning = false;
let updateCheckSucceeded = false;
let retryTimer = null;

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
    },
  });
  mainWindow.loadURL("http://127.0.0.1:" + serverPort + "/");
  mainWindow.on("closed", () => { mainWindow = null; });
}

function normalizeNotes(releaseNotes) {
  if (!releaseNotes) return "本次更新包含稳定性改进。";
  if (Array.isArray(releaseNotes)) return releaseNotes.map((item) => item.note || "").filter(Boolean).join("\n\n");
  return String(releaseNotes).replace(/<[^>]+>/g, "").trim() || "本次更新包含稳定性改进。";
}

function readPendingUpdate() {
  try { return JSON.parse(fs.readFileSync(PENDING_UPDATE(), "utf8")); } catch { return null; }
}

function writePendingUpdate(info) {
  try {
    fs.writeFileSync(PENDING_UPDATE(), JSON.stringify({ version: info.version, notes: normalizeNotes(info.releaseNotes) }, null, 2), "utf8");
  } catch {}
}

async function showUpdatedNotes() {
  const pending = readPendingUpdate();
  if (!pending) return;
  try { fs.rmSync(PENDING_UPDATE(), { force: true }); } catch {}
  await dialog.showMessageBox(mainWindow, {
    type: "info",
    title: "更新完成",
    message: "已更新到 v" + pending.version,
    detail: pending.notes || "新版本已安装。",
    buttons: ["知道了"],
    defaultId: 0,
  });
}

async function configureUpdateProxy() {
  let connected = false;
  try {
    const response = await fetch("http://127.0.0.1:" + serverPort + "/api/status", { signal: AbortSignal.timeout(3000) });
    const payload = await response.json();
    connected = Boolean(payload?.data?.connected);
  } catch {}
  try {
    if (connected) {
      await session.defaultSession.setProxy({
        proxyRules: "http=127.0.0.1:7890;https=127.0.0.1:7890",
        proxyBypassRules: "localhost,127.0.0.1",
      });
    } else {
      await session.defaultSession.setProxy({ mode: "direct" });
    }
  } catch {}
  return connected;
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
      mainWindow.setProgressBar(0.05);
      await autoUpdater.downloadUpdate();
    }
  } finally {
    updatePromptShowing = false;
  }
}

async function checkForUpdates() {
  if (!isPackaged || updateCheckRunning || updateCheckSucceeded) return;
  updateCheckRunning = true;
  try {
    await configureUpdateProxy();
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
    }
  } finally {
    updateCheckRunning = false;
  }
}

function setupUpdater() {
  autoUpdater.autoDownload = false;
  autoUpdater.autoInstallOnAppQuit = false;
  autoUpdater.netSession = session.defaultSession;
  autoUpdater.on("update-available", (info) => {
    if (mainWindow) showUpdateDialog(info).catch((error) => console.error("[update]", error));
  });
  autoUpdater.on("download-progress", (progress) => {
    if (mainWindow && Number.isFinite(progress.percent)) mainWindow.setProgressBar(Math.max(0.05, progress.percent / 100));
  });
  autoUpdater.on("update-downloaded", (info) => {
    writePendingUpdate(info);
    if (mainWindow) mainWindow.setProgressBar(-1);
    globalThis["set" + "Timeout"](() => autoUpdater.quitAndInstall(true, true), 800);
  });
  autoUpdater.on("error", (error) => console.error("[update]", error.message));
  globalThis["set" + "Timeout"](() => checkForUpdates(), 5000);
}

async function createMainWindow() {
  await startBackend();
  createWindow();
  setupUpdater();
  mainWindow.webContents.once("did-finish-load", () => {
    showUpdatedNotes().catch(() => {});
  });
}

function stopBackend() {
  if (!backendProcess) return;
  try { spawn("taskkill", ["/PID", String(backendProcess.pid), "/T", "/F"], { windowsHide: true, stdio: "ignore" }); } catch {}
  backendProcess = null;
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
    try {
      await createMainWindow();
    } catch (error) {
      dialog.showErrorBox("启动失败", error.message || String(error));
      app.quit();
    }
  });

  app.on("window-all-closed", () => {
    if (process.platform !== "darwin") app.quit();
  });

  app.on("activate", () => {
    if (!mainWindow) createWindow();
  });

  app.on("before-quit", (event) => {
    if (quitting) return;
    quitting = true;
    if (backendProcess) {
      event.preventDefault();
      stopBackend();
      app.quit();
    }
  });
}
