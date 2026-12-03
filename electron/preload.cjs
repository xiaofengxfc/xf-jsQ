// 预加载桥：只把「开机自启」这一对方法暴露给页面，别的什么都不给。
// contextIsolation + sandbox 保持开启，页面拿不到 Node。
const { contextBridge, ipcRenderer } = require("electron");

contextBridge.exposeInMainWorld("xfDesktop", {
  getAutostart: () => ipcRenderer.invoke("xf:autostart-get"),
  setAutostart: (enabled) => ipcRenderer.invoke("xf:autostart-set", Boolean(enabled)),
});
