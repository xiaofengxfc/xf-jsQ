// 开机自启：Windows 下写注册表 Run 项（Electron 的 setLoginItemSettings 内部就是做这个）。
// 注意：只有 application entry（electron/main.mjs）能静态 import { app } from "electron"，
// 被它导入的子模块必须走 createRequire，否则解析到 npm 的 shim，拿不到真实 API。
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { app } = require("electron");

const KEY_ARG = "--autostart";

export function isSupported() {
  // 只有打包后的 Windows/macOS 桌面程序才有意义；开发模式下会把 electron.exe 写进自启项，没有意义。
  return app.isPackaged && (process.platform === "win32" || process.platform === "darwin");
}

export function readEnabled() {
  if (!isSupported()) return false;
  try {
    return Boolean(app.getLoginItemSettings({ args: [KEY_ARG] }).openAtLogin);
  } catch {
    return false;
  }
}

export function writeEnabled(enabled) {
  if (!isSupported()) return { supported: false, enabled: false };
  try {
    // openAsHidden：开机自启时不弹主窗口，先待在托盘里，避免开机被窗口糊一脸。
    const settings = { openAtLogin: Boolean(enabled), args: [KEY_ARG] };
    if (process.platform === "darwin") settings.openAsHidden = true;
    app.setLoginItemSettings(settings);
    return { supported: true, enabled: readEnabled() };
  } catch (error) {
    return { supported: true, enabled: readEnabled(), error: error.message || String(error) };
  }
}

/** 本次启动是不是由开机自启拉起来的（用来决定要不要把窗口藏起来）。 */
export function launchedAtLogin() {
  try {
    return Boolean(app.getLoginItemSettings({ args: [KEY_ARG] }).wasOpenedAtLogin);
  } catch {
    return false;
  }
}
