// 预加载桥：只暴露「开机自启」与「检查更新」这两组能力，别的什么都不给。
// contextIsolation + sandbox 保持开启，页面拿不到 Node。
const { contextBridge, ipcRenderer } = require("electron");

contextBridge.exposeInMainWorld("xfDesktop", {
  getAutostart: () => ipcRenderer.invoke("xf:autostart-get"),
  setAutostart: (enabled) => ipcRenderer.invoke("xf:autostart-set", Boolean(enabled)),
  getAppVersion: () => ipcRenderer.invoke("xf:app-version"),
  update: {
    getState: () => ipcRenderer.invoke("xf:update-state"),
    check: () => ipcRenderer.invoke("xf:update-check"),
    download: () => ipcRenderer.invoke("xf:update-download"),
    install: () => ipcRenderer.invoke("xf:update-install"),
    openReleasePage: () => ipcRenderer.invoke("xf:update-open-release"),
    // 主进程推状态：下载进度、检查结果都走这条通道，页面不用自己轮询。
    onChange: (handler) => {
      if (typeof handler !== "function") return () => {};
      const listener = (_event, state) => handler(state);
      ipcRenderer.on("xf:update", listener);
      return () => ipcRenderer.removeListener("xf:update", listener);
    },
  },
});
