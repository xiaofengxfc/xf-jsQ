import { exitNodeName, pickListHtml, accelerateScope } from "/shared/game-library.js";

const $ = (selector) => document.querySelector(selector);
const $$ = (selector) => Array.from(document.querySelectorAll(selector));

const state = { status: null, busy: null };

async function api(path, body) {
  const response = await fetch(path, {
    method: body === undefined ? "GET" : "POST",
    headers: body === undefined ? {} : { "Content-Type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  let payload = null;
  try { payload = await response.json(); } catch { payload = { ok: false, error: "响应解析失败" }; }
  if (!response.ok || !payload.ok) {
    const error = new Error(payload.error || "HTTP " + response.status);
    error.code = payload.code || null;
    throw error;
  }
  return payload.data;
}

let toastTimer = null;
function toast(message, ok = false) {
  const node = $("#toast");
  node.textContent = message;
  node.classList.toggle("ok", ok);
  node.classList.add("show");
  if (toastTimer) window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => node.classList.remove("show"), 5000);
}

function formatMs(value) {
  return value === null || value === undefined || !Number.isFinite(Number(value)) ? "--" : Math.round(Number(value)) + " ms";
}

function latencyClass(value) {
  if (value === null || value === undefined) return "none";
  if (value < 100) return "good";
  if (value < 200) return "mid";
  return "bad";
}

function selectedNode() {
  const status = state.status;
  if (!status) return null;
  if (status.selected) return status.nodes.find((node) => node.name === status.selected) || null;
  return status.nodes.filter((node) => node.latency && node.latency.avg !== null).sort((a, b) => a.latency.avg - b.latency.avg)[0] || null;
}

function render() {
  const status = state.status;
  if (!status) return;
  const connected = Boolean(status.connected);
  // 连接可能是"只加速某个游戏"（游戏页/磁贴建连）。这一页的圆圈代表全局代理，
  // 所以只有「已连接 + 全局」才算开着；游戏分流状态下点它应该是切到全局，而不是断开。
  const scope = accelerateScope(status);
  const globalOn = connected && scope === "global";
  const circle = $("#vpnCircle");
  circle.classList.toggle("connected", globalOn);
  circle.classList.toggle("busy", Boolean(state.busy));
  // 预热期间也允许直接连接：connect 会接管预热，不需要让用户干等（G1）。
  circle.disabled = Boolean(state.busy || status.busy);
  circle.setAttribute("aria-pressed", globalOn ? "true" : "false");

  const label = globalOn ? "点击断开" : state.busy === "connect" ? "连接中…" : connected ? "切换为全局" : "点击连接";
  $("#vpnLabel").textContent = label;
  $("#vpnState").textContent = globalOn
    ? "全局代理已开启 · 点击圆圈关闭"
    : connected
      ? "当前只加速了游戏 · 点击圆圈切换为全局代理"
      : "未连接 · 点击圆圈开启全局代理";

  const pill = $("#proxyStatusPill");
  pill.classList.toggle("on", connected);
  pill.querySelector("span").textContent = connected ? "已连接" : "未连接";

  const mode = status.settings?.mode || "tun";
  $$("#proxyModeSwitch button").forEach((button) => button.classList.toggle("active", button.dataset.mode === mode));
  $("#proxyMode").textContent = mode === "tun" ? "TUN" : "系统代理";

  // 与游戏库、加速页共用同一套节点选择弹窗，出口节点直接显示真实线路名。
  const nodeName = exitNodeName(status);
  $("#proxyNode").textContent = nodeName;
  $("#proxyNodeName").textContent = nodeName;
  // 与游戏页一致：测速预热期间也能选节点（G4）。
  $("#proxyNodeBtn").disabled = Boolean(state.busy || status.busy);

  const node = selectedNode();
  const latency = node?.latency?.avg ?? null;
  const latencyNode = $("#proxyLatency");
  latencyNode.textContent = formatMs(latency);
  latencyNode.className = latencyClass(latency);
  $("#proxyPort").textContent = status.settings?.mixedPort || "--";
  $("#proxyWarning").hidden = Boolean(status.subscription?.count);
}

async function refreshStatus() {
  state.status = await api("/api/status");
  render();
}

async function withBusy(label, task) {
  state.busy = label;
  render();
  try {
    await task();
  } catch (error) {
    if (error.code === "ELEVATION_REQUIRED") {
      toast("TUN 模式需要管理员权限：请用 start-admin.bat 启动，或切换到「系统代理」后重试。");
    } else {
      toast(error.message || String(error));
    }
  } finally {
    state.busy = null;
    render();
    try { await refreshStatus(); } catch {}
  }
}

async function toggleProxy() {
  const status = state.status;
  if (!status) return;
  // 只有「已经在跑全局代理」时才断开；游戏分流状态下点圆圈等于切到全局代理，
  // 以前这里一律当断开处理，用户点"打开全局代理"看到的就是连接自己关掉了。
  const globalOn = Boolean(status.connected) && accelerateScope(status) === "global";
  if (globalOn) {
    await withBusy("disconnect", async () => {
      await api("/api/disconnect", {});
      toast("代理已关闭", true);
    });
    return;
  }
  if (!status.subscription?.count) {
    toast("还没有节点订阅，请先到设置里导入订阅链接。");
    return;
  }
  await withBusy("connect", async () => {
    await api("/api/connect", { mode: status.settings.mode, global: true });
    toast(status.connected ? "已切换为全局代理" : "全局代理已开启", true);
  });
}

async function setMode(mode) {
  try {
    await api("/api/settings", { mode });
    toast(mode === "tun" ? "已切换为 TUN 模式" : "已切换为系统代理模式", true);
    await refreshStatus();
  } catch (error) {
    toast(error.message || String(error));
  }
}

async function setNode(value) {
  try {
    await api("/api/select", { node: value });
    await refreshStatus();
    toast(value ? "已选择节点：" + value : "已切换为自动选择", true);
  } catch (error) {
    toast(error.message || String(error));
  }
}

function bind() {
  $("#vpnCircle").addEventListener("click", toggleProxy);
  $$("#proxyModeSwitch button").forEach((button) => button.addEventListener("click", () => setMode(button.dataset.mode)));
  $("#proxyNodeBtn").addEventListener("click", () => {
    $("#nodePickerList").innerHTML = pickListHtml(state.status);
    $("#nodeModal").hidden = false;
  });
  $("#closeNodeModal").addEventListener("click", () => { $("#nodeModal").hidden = true; });
  $("#nodeModal").addEventListener("click", (event) => {
    if (event.target === $("#nodeModal")) $("#nodeModal").hidden = true;
  });
  $("#nodePickerList").addEventListener("click", (event) => {
    const row = event.target.closest("[data-node]");
    if (!row) return;
    $("#nodeModal").hidden = true;
    setNode(row.dataset.node);
  });
}

async function boot() {
  bind();
  try { await refreshStatus(); } catch (error) { toast("无法连接本地服务：" + error.message); }
  const poll = async () => {
    try { await refreshStatus(); } catch {}
    window.setTimeout(poll, 2500);
  };
  window.setTimeout(poll, 2500);
}

boot();
