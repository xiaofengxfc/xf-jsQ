const $ = (selector) => document.querySelector(selector);

const state = {
  status: null,
  steam: null,
  mode: "tun",
  busy: null,
  pendingAction: null,
};

function escapeHtml(value) {
  return String(value ?? "").replace(/[&<>"']/g, (char) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[char]));
}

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
  return status.nodes
    .filter((node) => node.latency && node.latency.avg !== null)
    .sort((a, b) => a.latency.avg - b.latency.avg)[0] || null;
}

function render() {
  const status = state.status;
  if (!status) return;
  const steam = state.steam || {};
  const connected = Boolean(status.connected);
  const steamActive = connected && status.activeGame?.id === "steam";

  const globalStatus = $("#globalStatus");
  globalStatus.classList.toggle("on", connected);
  globalStatus.querySelector("span").textContent = connected ? "加速中" : "未加速";

  const pathText = steam.installed ? (steam.steamExe || steam.steamPath) : "未找到 Steam，点击“开始加速”选择安装位置";
  $("#steamPathText").textContent = pathText;
  $("#steamPathText").title = pathText;
  const badge = $("#steamBadge");
  badge.textContent = steam.installed ? "已就绪" : "未找到";
  badge.className = "badge " + (steam.installed ? "ok" : "warn");

  $("#accelerateBtn").textContent = steamActive ? "停止加速" : "开始加速";
  $("#accelerateBtn").classList.toggle("disconnect", steamActive);
  $("#openSteamBtn").disabled = Boolean(state.busy || status.busy);

  const mode = state.mode || status.settings?.mode || "tun";
  document.querySelectorAll("#modeToggle button").forEach((button) => button.classList.toggle("active", button.dataset.mode === mode));
  $("#routeMode").textContent = mode === "tun" ? "TUN" : "系统代理";

  const node = selectedNode();
  $("#routeNode").textContent = node ? node.name : connected ? "AUTO 自动选择" : "自动选择";
  const latency = node?.latency?.avg ?? null;
  const latencyNode = $("#routeLatency");
  latencyNode.textContent = connected || latency !== null ? formatMs(latency) : "--";
  latencyNode.className = latencyClass(latency);
  $("#routeCount").textContent = (status.subscription?.count || 0) + " 个";

  $("#subscriptionWarning").hidden = Boolean(status.subscription?.count);
  $("#permissionWarning").hidden = Boolean(status.core?.admin || mode !== "tun");
  $("#accelerateBtn").disabled = Boolean(state.busy || status.busy);
}

async function refreshStatus() {
  const status = await api("/api/status");
  state.status = status;
  if (status.settings?.mode) state.mode = status.settings.mode;
  render();
}

async function loadAll() {
  const [status, steam] = await Promise.all([api("/api/status"), api("/api/steam")]);
  state.status = status;
  state.steam = steam;
  if (status.settings?.mode) state.mode = status.settings.mode;
  render();
}

function openPathModal(action) {
  state.pendingAction = action;
  $("#pathModal").hidden = false;
  $("#steamPathInput").value = state.steam?.steamPath || "";
  window.setTimeout(() => $("#steamPathInput").focus(), 60);
}

function closePathModal() {
  $("#pathModal").hidden = true;
  state.pendingAction = null;
}

async function withBusy(label, task) {
  state.busy = label;
  render();
  try {
    await task();
  } catch (error) {
    if (error.code === "ELEVATION_REQUIRED") {
      toast("TUN 模式需要管理员权限：请用 start-admin.bat 启动，或在主页切换到「系统代理」后重试。");
    } else {
      toast(error.message || String(error));
    }
  } finally {
    state.busy = null;
    render();
    try { await refreshStatus(); } catch {}
  }
}

async function accelerate() {
  const status = state.status;
  if (!status) return;
  if (status.connected && status.activeGame?.id === "steam") {
    await withBusy("disconnect", async () => {
      await api("/api/disconnect", {});
      toast("Steam 加速已停止", true);
    });
    return;
  }
  if (!status.subscription?.count) {
    toast("还没有节点订阅，请先到设置里导入订阅链接。");
    return;
  }
  if (!state.steam?.installed) {
    openPathModal("accelerate");
    return;
  }
  await withBusy("connect", async () => {
    await api("/api/connect", { mode: state.mode, profile: "steam" });
    toast("Steam 加速已开启", true);
  });
}

async function openSteam() {
  if (!state.steam?.installed) {
    openPathModal("launch");
    return;
  }
  await withBusy("launch", async () => {
    await api("/api/steam/launch", {});
    toast("正在打开 Steam", true);
  });
}

async function savePath() {
  const value = $("#steamPathInput").value.trim();
  if (!value) return toast("请填写 steam.exe 或 Steam 安装目录");
  try {
    state.steam = await api("/api/steam/path", { path: value });
    const action = state.pendingAction;
    closePathModal();
    render();
    toast("Steam 路径已保存", true);
    if (action === "accelerate") await accelerate();
    if (action === "launch") await openSteam();
  } catch (error) {
    toast(error.message || String(error));
  }
}

async function browseSteam() {
  try {
    const result = await api("/api/steam/browse", {});
    if (result.cancelled) return;
    state.steam = result;
    const action = state.pendingAction;
    closePathModal();
    render();
    toast("Steam 路径已保存", true);
    if (action === "accelerate") await accelerate();
    if (action === "launch") await openSteam();
  } catch (error) {
    toast(error.message || String(error));
  }
}

async function setMode(mode) {
  state.mode = mode;
  render();
  try {
    await api("/api/settings", { mode });
    toast(mode === "tun" ? "已切换为 TUN 模式" : "已切换为系统代理模式", true);
  } catch (error) {
    toast(error.message || String(error));
  }
}

function bind() {
  $("#accelerateBtn").addEventListener("click", accelerate);
  $("#openSteamBtn").addEventListener("click", openSteam);
  document.querySelectorAll("#modeToggle button").forEach((button) => {
    button.addEventListener("click", () => setMode(button.dataset.mode));
  });
  $("#closePathModal").addEventListener("click", closePathModal);
  $("#cancelPathBtn").addEventListener("click", closePathModal);
  $("#savePathBtn").addEventListener("click", savePath);
  $("#browseSteamBtn").addEventListener("click", browseSteam);
  $("#steamPathInput").addEventListener("keydown", (event) => {
    if (event.key === "Enter") savePath();
  });
  $("#pathModal").addEventListener("click", (event) => {
    if (event.target === $("#pathModal")) closePathModal();
  });
}

async function boot() {
  bind();
  try {
    await loadAll();
  } catch (error) {
    toast("无法连接本地服务：" + error.message);
  }
  const poll = async () => {
    try { await refreshStatus(); } catch {}
    window.setTimeout(poll, 2500);
  };
  window.setTimeout(poll, 2500);
}

boot();
