// 「更新」页：版本信息、更新日志、下载与安装。
// 真正的更新能力在 Electron 主进程（electron-updater），这里只通过 preload 暴露的
// window.xfDesktop.update 读写状态；浏览器里打开时降级成"只能看、不能装"。
const $ = (selector) => document.querySelector(selector);

const bridge = window.xfDesktop?.update || null;

const state = {
  appVersion: "",
  packaged: false,
  update: null,
  busy: false,
};

let toastTimer = null;
function toast(message, ok = false) {
  const node = $("#toast");
  node.textContent = message;
  node.classList.toggle("ok", ok);
  node.classList.add("show");
  if (toastTimer) window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => node.classList.remove("show"), 5000);
}

function formatBytes(bytes) {
  const value = Number(bytes);
  if (!Number.isFinite(value) || value <= 0) return "";
  if (value >= 1024 * 1024 * 1024) return (value / (1024 * 1024 * 1024)).toFixed(2) + " GB";
  if (value >= 1024 * 1024) return (value / (1024 * 1024)).toFixed(1) + " MB";
  return Math.max(1, Math.round(value / 1024)) + " KB";
}

function formatTime(iso) {
  if (!iso) return "--";
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "--";
  const pad = (number) => String(number).padStart(2, "0");
  return pad(date.getMonth() + 1) + "-" + pad(date.getDate()) + " " + pad(date.getHours()) + ":" + pad(date.getMinutes());
}

function setPill(text, tone = "") {
  const pill = $("#updatePill");
  pill.classList.toggle("on", tone === "on");
  pill.classList.toggle("warn", tone === "warn");
  pill.querySelector("span").textContent = text;
}

function renderNotes(update) {
  const panel = $("#notesPanel");
  const list = $("#notesList");
  const notes = Array.isArray(update?.notes) ? update.notes : [];
  if (!notes.length) {
    panel.hidden = true;
    list.innerHTML = "";
    return;
  }
  panel.hidden = false;
  $("#notesTitle").textContent = "v" + (update.latestVersion || "") + " 更新日志";
  const meta = [update.releaseDate ? "发布于 " + update.releaseDate : "", formatBytes(update.size) ? "安装包 " + formatBytes(update.size) : ""].filter(Boolean);
  $("#notesMeta").textContent = meta.join(" · ");
  list.innerHTML = notes.map((item) => (
    '<li class="' + (item.bullet ? "bullet" : "plain") + '">' + escapeHtml(item.text) + "</li>"
  )).join("");
}

function escapeHtml(value) {
  return String(value ?? "").replace(/[&<>"']/g, (char) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[char]));
}

function render() {
  const update = state.update;
  const stage = update?.stage || "idle";
  $("#currentVersion").textContent = state.appVersion ? "v" + state.appVersion : "--";
  $("#latestVersion").textContent = update?.latestVersion ? "v" + update.latestVersion : "--";
  $("#checkedAt").textContent = formatTime(update?.checkedAt);
  $("#latestMeta").textContent = update?.latestVersion
    ? [update.releaseDate || "", formatBytes(update.size)].filter(Boolean).join(" · ") || "已获取"
    : "还没有检查";

  const progressWrap = $("#progressWrap");
  const downloadBtn = $("#downloadBtn");
  const installBtn = $("#installBtn");
  const checkBtn = $("#checkBtn");
  progressWrap.hidden = true;
  downloadBtn.hidden = true;
  installBtn.hidden = true;
  // 浏览器里没有 IPC，检查按钮只能是灰的：每次 render 都按同一规则算，
  // 不然 boot 里禁用的按钮会被这里重新启用，看着能点、点了只弹一句提示。
  checkBtn.disabled = !bridge || state.busy || stage === "checking" || stage === "downloading";
  $("#statusError").hidden = true;

  const statusText = $("#statusText");
  switch (stage) {
    case "checking":
      statusText.textContent = "正在检查更新…";
      setPill("检查中", "warn");
      break;
    case "current":
      statusText.textContent = "已是最新版本，不用更新。";
      setPill("已是最新", "on");
      break;
    case "available":
      statusText.textContent = "发现新版本 v" + (update.latestVersion || "") + "，下载完成后退出并安装就能用上。";
      downloadBtn.hidden = false;
      setPill("有新版本", "warn");
      break;
    case "downloading": {
      const percent = Math.max(0, Math.min(100, Number(update.percent) || 0));
      statusText.textContent = "正在下载安装包 " + Math.round(percent) + "%…";
      progressWrap.hidden = false;
      $("#progressBar").style.width = percent + "%";
      setPill("下载中 " + Math.round(percent) + "%", "warn");
      break;
    }
    case "downloaded":
      statusText.textContent = "安装包已下载完成，点「退出并安装」会关闭客户端、装好新版本再自动打开。";
      installBtn.hidden = false;
      setPill("可安装", "on");
      break;
    case "error":
      statusText.textContent = "检查更新没有成功。";
      $("#statusError").hidden = false;
      $("#statusError").textContent = update.error || "未知错误";
      downloadBtn.hidden = !update.latestVersion;
      setPill("更新失败", "warn");
      break;
    case "unsupported":
      statusText.textContent = state.packaged ? "当前版本没有可用的更新源。" : "开发模式（未打包）不检查更新，安装到本机后才生效。";
      setPill("不可用", "");
      break;
    default:
      statusText.textContent = bridge ? "点右上角「检查更新」，看看有没有新版本。" : "浏览器里只能查看版本信息，检查更新请在桌面客户端里做。";
      setPill("待检查", "");
  }

  renderNotes(update && (stage === "available" || stage === "downloading" || stage === "downloaded" || stage === "error") ? update : null);
}

async function withBusy(task) {
  state.busy = true;
  render();
  try {
    await task();
  } finally {
    state.busy = false;
    render();
  }
}

async function check() {
  if (!bridge) {
    toast("浏览器里没法检查更新，请用桌面客户端");
    return;
  }
  await withBusy(async () => {
    try {
      const next = await bridge.check();
      if (next) state.update = next;
      if (state.update?.stage === "current") toast("已经是最新版本", true);
      else if (state.update?.stage === "available") toast("发现新版本 v" + state.update.latestVersion);
      else if (state.update?.stage === "error") toast("检查更新失败：" + (state.update.error || "未知错误"));
    } catch (error) {
      toast("检查更新失败：" + (error.message || error));
    }
  });
}

async function download() {
  if (!bridge) return;
  await withBusy(async () => {
    try {
      const next = await bridge.download();
      if (next) state.update = next;
    } catch (error) {
      toast("下载失败：" + (error.message || error));
    }
  });
}

async function install() {
  if (!bridge) return;
  try {
    const next = await bridge.install();
    if (next?.error) toast(next.error);
  } catch (error) {
    toast("安装失败：" + (error.message || error));
  }
}

function bind() {
  $("#checkBtn").addEventListener("click", check);
  $("#downloadBtn").addEventListener("click", download);
  $("#installBtn").addEventListener("click", install);
  $("#releaseBtn").addEventListener("click", () => {
    if (bridge?.openReleasePage) {
      bridge.openReleasePage();
      return;
    }
    // 浏览器里没有 IPC：用新窗口打开发布页，别把控制台自己导航走。
    window.open("https://github.com/xiaofengxfc/xf-jsQ/releases/latest", "_blank", "noopener");
  });
}

async function boot() {
  bind();
  // 浏览器里也能显示版本：后端 /api/status 回的就是 package.json 的版本。
  try {
    const response = await fetch("/api/status");
    const payload = await response.json();
    state.appVersion = String(payload?.data?.version || "");
  } catch {}
  if (window.xfDesktop?.getAppVersion) {
    try {
      const info = await window.xfDesktop.getAppVersion();
      state.appVersion = String(info?.version || state.appVersion);
      state.packaged = Boolean(info?.packaged);
    } catch {}
  }
  $("#bridgeHint").hidden = Boolean(bridge);
  if (!bridge) {
    $("#checkBtn").disabled = true;
    $("#checkBtn").title = "浏览器里没有检查更新的权限";
    render();
    return;
  }
  try {
    state.update = await bridge.getState();
  } catch {}
  render();
  // 主进程主动推：下载进度、检查结果都不需要页面轮询。
  bridge.onChange((next) => {
    state.update = next;
    render();
  });
}

boot();
