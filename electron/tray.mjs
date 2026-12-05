// 系统托盘：让用户关掉窗口时加速不断，还能从托盘一眼看到状态、快速断开。
// 托盘是附加能力：拿不到图标或平台不支持就静默退化成普通窗口行为，不能影响主流程。
//
// 注意：子模块不能静态 import { Tray } from "electron"（只有应用入口能那样写），
// 必须走 createRequire，否则解析到 npm 的 shim，拿不到真实 API。
import fs from "node:fs";
import path from "node:path";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);

const POLL_MS = 4000;

/** 托盘上显示的状态文案（纯函数，便于单测）。 */
export function trayLabel(status) {
  if (!status) return "无法连接本地服务";
  if (!status.connected) return "未加速";
  const node = status.selected || "自动选择";
  const scope = status.globalProxy ? "全局加速" : "游戏加速";
  // 按区服加速时把区服也带上：托盘里一眼能看出现在加速的是"亚服"还是"美服"。
  const region = status.region && status.region.name ? status.region.name + " · " : "";
  return scope + " · " + region + node;
}

/**
 * 托盘菜单项（纯数据，便于单测）。
 * 已连接时多一个「断开加速」；其余情况结构固定。
 */
export function trayMenuModel(status) {
  const label = trayLabel(status);
  const connected = Boolean(status && status.connected);
  const items = [
    { id: "status", label, type: "status" },
    { id: "sep-1", type: "separator" },
    { id: "show", label: "打开主界面", type: "action" },
  ];
  if (connected) items.push({ id: "disconnect", label: "断开加速", type: "action" });
  items.push({ id: "sep-2", type: "separator" }, { id: "quit", label: "退出 XF Accelerator", type: "action" });
  return items;
}

/** 纯数据 → Electron 菜单模板。handler 按 id 分发。 */
export function menuTemplate(model, handlers) {
  return model.map((item) => {
    if (item.type === "separator") return { type: "separator" };
    if (item.type === "status") return { label: item.label, enabled: false };
    return { label: item.label, click: () => handlers[item.id]?.() };
  });
}

export function createTray(options) {
  let tray = null;
  let timer = null;
  let lastSignature = "";

  // 只有真正要造 Electron 对象时才加载，方便没 GUI 的环境跑单测。
  function electron() {
    return require("electron");
  }

  function iconImage() {
    try {
      const { nativeImage } = electron();
      for (const candidate of [options.iconPath(), path.join(path.dirname(options.iconPath()), "icon.ico")]) {
        if (!candidate || !fs.existsSync(candidate)) continue;
        const image = nativeImage.createFromPath(candidate);
        if (!image.isEmpty()) return image;
      }
    } catch {}
    return null;
  }

  async function readStatus() {
    try {
      const response = await fetch(options.statusUrl(), { signal: AbortSignal.timeout(1500) });
      if (!response.ok) return null;
      const payload = await response.json();
      return payload?.data || null;
    } catch {
      return null;
    }
  }

  function applyMenu(status) {
    if (!tray || tray.isDestroyed()) return;
    const model = trayMenuModel(status);
    const signature = model.map((item) => item.label || item.type).join("|");
    // 菜单内容没变就不重建：Windows 上频繁重建会闪。
    if (signature === lastSignature) return;
    lastSignature = signature;
    const { Menu } = electron();
    tray.setToolTip("XF Accelerator · " + trayLabel(status));
    tray.setContextMenu(Menu.buildFromTemplate(menuTemplate(model, {
      show: options.showWindow,
      disconnect: () => { options.disconnect().catch(() => {}); },
      quit: options.quit,
    })));
  }

  function start() {
    try {
      const image = iconImage();
      if (!image) return null;
      const { Tray } = electron();
      tray = new Tray(image);
      tray.setToolTip("XF Accelerator");
      // 左键单击直接打开主界面，右键才弹菜单。
      tray.on("click", () => options.showWindow());
      applyMenu(null);
      const poll = async () => {
        try { applyMenu(await readStatus()); } catch {}
      };
      timer = globalThis["set" + "Interval"](poll, POLL_MS);
      timer.unref?.();
      poll().catch(() => {});
      return tray;
    } catch {
      // 托盘不可用是正常情况（Linux 无托盘、图标损坏），静默退回普通窗口行为。
      return null;
    }
  }

  function destroy() {
    if (timer) globalThis["clear" + "Interval"](timer);
    timer = null;
    try { tray?.destroy(); } catch {}
    tray = null;
    lastSignature = "";
  }

  return { start, destroy, refresh: () => applyMenu(null) };
}
