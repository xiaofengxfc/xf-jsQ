const $ = (selector) => document.querySelector(selector);
const $$ = (selector) => Array.from(document.querySelectorAll(selector));
const state = { status: null, tab: "home", busy: false, games: [], scanning: false };
let toastTimer = null;

async function api(path, body) {
  const response = await fetch(path, {
    method: body === undefined ? "GET" : "POST",
    headers: body === undefined ? {} : { "Content-Type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  let payload = null;
  try { payload = await response.json(); } catch { payload = { ok: false, error: "响应解析失败" }; }
  if (!response.ok || !payload.ok) throw new Error(payload.error || ("HTTP " + response.status));
  return payload.data;
}

function toast(message, ok = false) {
  const node = $("#toast");
  node.textContent = message;
  node.style.background = ok ? "rgba(14,159,110,.94)" : "rgba(16,24,40,.92)";
  node.classList.add("show");
  if (toastTimer) clearTimeout(toastTimer);
  toastTimer = setTimeout(() => node.classList.remove("show"), 3200);
}

function formatMs(value) {
  return value === null || value === undefined || !Number.isFinite(Number(value)) ? "--" : Math.round(Number(value)) + " ms";
}
function formatTraffic(bytes) {
  const value = Number(bytes) || 0;
  if (value < 1024 * 1024) return Math.round(value / 1024) + " KB";
  if (value < 1024 * 1024 * 1024) return (value / 1024 / 1024).toFixed(1) + " MB";
  return (value / 1024 / 1024 / 1024).toFixed(2) + " GB";
}
function latencyClass(value) {
  if (value === null || value === undefined) return "";
  if (value < 100) return "good";
  if (value < 200) return "mid";
  return "bad";
}
function currentLatency(status) {
  const node = status.nodes.find((item) => item.name === status.selected);
  return node?.latency?.avg ?? null;
}

function render() {
  try {
    renderUnsafe();
  } catch (error) {
    // 单个区块出错时宁可少一块，也不能整页空白，更不能让节点列表跟着消失。
    console.error("render failed: " + (error && error.message));
  }
}

function renderUnsafe() {
  const status = state.status;
  if (!status) return;
  const connected = Boolean(status.connected);
  const connecting = Boolean(status.connecting || status.busy === "connect");
  const busy = Boolean(state.busy || status.busy);

  const pill = $("#statusPill");
  pill.classList.toggle("on", connected);
  pill.classList.toggle("busy", !connected && connecting);
  pill.querySelector("span").textContent = connected ? "已连接" : connecting ? "连接中" : "未连接";

  const circle = $("#vpnButton");
  circle.classList.toggle("connected", connected);
  circle.classList.toggle("busy", busy || connecting);
  circle.disabled = busy || connecting;

  $("#vpnLabel").textContent = connected ? "点击断开" : connecting ? "连接中…" : "点击连接";
  $("#vpnState").textContent = connected ? "加速中" : connecting ? "正在连接…" : "未连接";
  $("#vpnSub").textContent = connected
    ? "全局流量正在通过加速通道"
    : connecting
      ? "正在启动内核并建立 VPN 通道"
      : "点击圆圈或下方按钮开启全局加速";

  const button = $("#connectBtn");
  button.textContent = connected ? "断开连接" : connecting ? "连接中…" : "立即加速";
  button.classList.toggle("disconnect", connected);
  button.disabled = busy || connecting;

  const latency = currentLatency(status);
  $("#metricNode").textContent = status.selected || "自动选择";
  $("#metricLatency").textContent = formatMs(latency);
  $("#metricTraffic").textContent = formatTraffic((status.stats?.download || 0) + (status.stats?.upload || 0));

  $("#subWarning").hidden = Boolean(status.subscription?.count);
  $("#nodeCount").textContent = status.nodes.length + " 个";
  $("#subMeta").textContent = status.subscription?.count
    ? "已导入 " + status.subscription.count + " 个节点" + (status.subscription.format ? " · " + status.subscription.format : "")
    : "尚未导入";
  renderSubscriptions(status.subscriptions || []);
  const tested = status.settings?.lastTestAt;
  $("#testedText").textContent = tested
    ? "上次测速 " + new Date(tested).toLocaleTimeString("zh-CN", { hour12: false })
    : "尚未测速";
  $("#versionText").textContent = "v" + status.version;
  $("#coreText").textContent = status.core?.running ? ("mihomo " + (status.core.version ? "v" + status.core.version : "运行中")) : "未启动";
  $("#portText").textContent = String(status.settings?.mixedPort || 7890);

  const select = $("#nodeSelect");
  const signature = status.nodes.map((node) => node.name).join("\u0001");
  if (select.dataset.signature !== signature) {
    select.dataset.signature = signature;
    select.innerHTML = '<option value="">自动选择（最低延迟）</option>' + status.nodes
      .map((node) => '<option value="' + escapeHtml(node.name) + '">' + escapeHtml(node.name) + "</option>")
      .join("");
  }
  if (document.activeElement !== select) select.value = status.selected || "";
  select.disabled = busy || status.nodes.length === 0;

  $("#autoSelect").checked = Boolean(status.settings?.autoSelect);

  const scope = status.settings?.accelScope === "selected" ? "selected" : "all";
  $$("#scopeSwitch button").forEach((button) => {
    button.classList.toggle("active", button.dataset.scope === (scope === "selected" ? "games" : "all"));
  });
  // 服务端历史版本可能把包名列表序列化成字符串，这里统一归一成数组，
  // 否则一次类型不符就会让整个 render 抛错，节点列表也跟着空白。
  const rawPicked = status.settings?.gamePackages;
  const picked = Array.isArray(rawPicked)
    ? rawPicked.filter((item) => typeof item === "string" && item)
    : typeof rawPicked === "string"
      ? rawPicked.split(",").map((item) => item.trim()).filter(Boolean)
      : [];
  $("#gameCount").textContent = picked.length + " 个";
  $("#scopeHint").textContent = scope === "selected"
    ? "只把勾选的游戏放进加速通道，其他应用直连"
    : "全局加速：所有应用都走加速通道";
  $("#gameEmpty").hidden = state.games.length > 0;
  renderGames(picked);

  const list = $("#nodeList");
  const latencySignature = status.nodes.map((node) => node.name + ":" + (node.latency?.avg ?? "")).join(",");
  if (list.dataset.signature !== signature + "|" + (status.selected || "") + "|" + latencySignature) {
    list.dataset.signature = signature + "|" + (status.selected || "") + "|" + latencySignature;
    list.innerHTML = status.nodes.map((node) => {
      const value = node.latency?.avg ?? null;
      return '<div class="node-row ' + (node.name === status.selected ? "active" : "") + '" data-node="' + escapeHtml(node.name) + '">' +
        '<span class="node-radio"></span>' +
        '<div class="node-info"><strong>' + escapeHtml(node.name) + '</strong><span>' + escapeHtml(node.type.toUpperCase()) + " · " + escapeHtml(node.server) + ":" + node.port + '</span></div>' +
        '<span class="node-latency ' + latencyClass(value) + '">' + (value === null ? "--" : Math.round(value) + " ms") + "</span>" +
        "</div>";
    }).join("");
    $$(".node-row").forEach((row) => row.addEventListener("click", () => selectNode(row.dataset.node)));
  }
  $("#nodeEmpty").hidden = status.nodes.length > 0;
  $("#subUrl").placeholder = status.subscription?.url || "https://example.com/sub";
}

function renderSubscriptions(list) {
  const box = $("#subList");
  if (!box) return;
  const signature = list.map((item) => item.id + ":" + item.count).join("|");
  if (box.dataset.signature === signature) return;
  box.dataset.signature = signature;
  if (!list.length) {
    box.innerHTML = "";
    return;
  }
  box.innerHTML = list.map((item) => (
    '<div class="sub-row"><div class="sub-row-main"><strong>' + escapeHtml(item.name || ("订阅 " + item.id)) + '</strong>' +
    '<small>' + escapeHtml(item.url) + '</small></div>' +
    '<span class="sub-count">' + item.count + " 个</span>" +
    '<button class="link-btn sub-remove" data-id="' + item.id + '">删除</button></div>'
  )).join("");
  $$(".sub-remove").forEach((button) => button.addEventListener("click", async () => {
    button.disabled = true;
    try {
      state.status = await api("/api/subscriptions/remove", { id: Number(button.dataset.id) });
      box.dataset.signature = "";
      render();
      toast("订阅已删除", true);
    } catch (error) {
      toast(error.message || String(error));
    } finally {
      button.disabled = false;
    }
  }));
}

function renderGames(picked) {
  const list = $("#gameList");
  if (!list) return;
  const pickedList = Array.isArray(picked) ? picked : [];
  const signature = state.games.map((game) => game.package).join(",") + "|" + pickedList.join(",");
  if (list.dataset.signature === signature) return;
  // 扫描结果为空时也要把签名记下来并清空旧内容，否则列表会一直停留在上一次的状态。
  list.dataset.signature = signature;
  const row = (game) => {
    const checked = pickedList.includes(game.package);
    return '<label class="game-row"><input type="checkbox" data-pkg="' + escapeHtml(game.package) + '"' + (checked ? " checked" : "") + ' />' +
      '<span><strong>' + escapeHtml(game.label) + '</strong><small>' + escapeHtml(game.package) + '</small></span>' +
      (game.game ? '<em class="game-tag">游戏</em>' : "") + "</label>";
  };
  const games = state.games.filter((item) => item.game);
  const others = state.games.filter((item) => !item.game);
  const parts = [];
  if (games.length) parts.push('<div class="game-group">识别到的游戏</div>' + games.map(row).join(""));
  if (others.length) parts.push('<div class="game-group">其他应用</div>' + others.map(row).join(""));
  list.innerHTML = parts.join("");
  $$("#gameList input[type=checkbox]").forEach((box) => {
    box.addEventListener("change", saveGames);
  });
}

async function saveGames(event) {
  const picked = $$("#gameList input[type=checkbox]:checked").map((box) => box.dataset.pkg);
  // 先本地回显，避免等服务端返回时勾选框闪回未选中。
  if (state.status?.settings) state.status.settings.gamePackages = picked;
  $("#gameCount").textContent = picked.length + " 个";
  try {
    state.status = await api("/api/settings", { gamePackages: picked });
    $("#gameList").dataset.signature = "";
    render();
    toast(picked.length ? "已添加 " + picked.length + " 个游戏" : "已清空游戏列表", true);
  } catch (error) {
    toast(error.message || String(error));
    if (event?.target) event.target.checked = !event.target.checked;
  }
}

async function scanGames() {
  if (state.scanning) return;
  state.scanning = true;
  const button = $("#scanGames");
  button.disabled = true;
  button.textContent = "扫描中…";
  try {
    const data = await api("/api/games");
    const scanned = data.games || [];
    if (!scanned.length) {
      const installed = data.installed;
      toast(installed
        ? "共 " + installed + " 个应用，没有识别到游戏，可先安装游戏后再扫描"
        : "没有读取到已安装应用，请确认权限后重试");
    }
    state.games = scanned;
    state.status = await api("/api/status");
    $("#gameList").dataset.signature = "";
    render();
    toast("扫描到 " + state.games.length + " 个游戏", true);
  } catch (error) {
    toast("扫描失败：" + (error.message || String(error)));
  } finally {
    state.scanning = false;
    button.disabled = false;
    button.textContent = "扫描";
  }
}

async function setScope(scope) {
  try {
    state.status = await api("/api/settings", { accelScope: scope });
    render();
    toast(scope === "selected" ? "已切换为仅加速游戏" : "已切换为全局加速", true);
    if (scope === "selected" && state.games.length === 0) await scanGames();
  } catch (error) {
    toast(error.message || String(error));
    render();
  }
}

function escapeHtml(value) {
  return String(value ?? "").replace(/[&<>"']/g, (char) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[char]));
}

async function refresh() {
  try {
    state.status = await api("/api/status");
    render();
  } catch (error) {
    // 本地服务尚未就绪时保持界面，下一次轮询会恢复
  }
}

function switchTab(tab) {
  state.tab = tab;
  $$(".tab").forEach((button) => button.classList.toggle("active", button.dataset.tab === tab));
  $$(".page").forEach((page) => page.classList.toggle("active", page.id === "page-" + tab));
  window.scrollTo({ top: 0, behavior: "instant" });
  // 第一次进入游戏页时自动扫一次，不用用户先点扫描才知道有哪些游戏。
  if (tab === "games" && state.games.length === 0 && !state.scanning) scanGames();
}

async function selectNode(name) {
  try {
    state.status = await api("/api/select", { node: name });
    render();
    toast(name ? "已选择节点：" + name : "已切换为自动选择", true);
  } catch (error) {
    toast(error.message || String(error));
  }
}

function nativeAction(action) {
  try {
    const bridge = window.XFNative;
    if (bridge) {
      if (action === "connect") bridge.connect();
      else if (action === "disconnect") bridge.disconnect();
      else if (action === "check-update") bridge.checkUpdate();
      else if (action.startsWith("open:")) bridge.openUrl(action.substring(5));
      return;
    }
    window.location.href = "xf://" + action;
  } catch (error) {
    toast(String(error));
  }
}

async function toggleConnect() {
  const status = state.status;
  if (!status) return;
  if (status.connected) {
    nativeAction("disconnect");
    toast("正在断开…");
    return;
  }
  if (!status.subscription?.count) {
    switchTab("settings");
    toast("请先导入节点订阅");
    return;
  }
  nativeAction("connect");
  toast("正在建立 VPN 连接…");
}

async function runTest() {
  if (state.busy) return;
  state.busy = true;
  $("#testBtn").disabled = true;
  $("#testBtn").textContent = "测速中…";
  toast("正在测速全部节点，请稍候…");
  try {
    state.status = await api("/api/test", {});
    render();
    toast("测速完成", true);
  } catch (error) {
    toast(error.message || String(error));
  } finally {
    state.busy = false;
    $("#testBtn").disabled = false;
    $("#testBtn").textContent = "测速";
  }
}

async function importSubscription() {
  const input = $("#subUrl");
  const url = input.value.trim();
  if (!url) { toast("请填写订阅链接"); input.focus(); return; }
  const button = $("#importBtn");
  button.disabled = true;
  button.textContent = "导入中…";
  try {
    state.status = await api("/api/subscription", { url });
    render();
    $("#subList").dataset.signature = "";
    render();
    toast("订阅已添加，当前共 " + state.status.nodes.length + " 个节点", true);
    input.value = "";
  } catch (error) {
    toast(error.message || String(error));
  } finally {
    button.disabled = false;
    button.textContent = "导入订阅";
  }
}

function bind() {
  $("#vpnButton").addEventListener("click", toggleConnect);
  $("#connectBtn").addEventListener("click", toggleConnect);
  $("#testBtn").addEventListener("click", runTest);
  $("#importBtn").addEventListener("click", importSubscription);
  $("#goSettings").addEventListener("click", () => switchTab("settings"));
  $("#checkUpdate").addEventListener("click", () => nativeAction("check-update"));
  $("#openGithub").addEventListener("click", () => nativeAction("open:https://github.com/xiaofengxfc/xf-jsQ"));
  $("#nodeSelect").addEventListener("change", (event) => selectNode(event.target.value));
  $$("#scanGames").forEach((button) => button.addEventListener("click", scanGames));
  $$("#scopeSwitch button").forEach((button) => {
    button.addEventListener("click", () => setScope(button.dataset.scope === "games" ? "selected" : "all"));
  });
  $("#autoSelect").addEventListener("change", async (event) => {
    try {
      state.status = await api("/api/settings", { autoSelect: event.target.checked });
      render();
      toast(event.target.checked ? "已开启自动选择" : "已关闭自动选择", true);
    } catch (error) { toast(error.message || String(error)); }
  });
  $("#githubToken").addEventListener("change", async (event) => {
    const value = event.target.value.trim();
    if (!value) return;
    try {
      state.status = await api("/api/settings", { githubToken: value });
      event.target.value = "";
      toast("GitHub Token 已保存", true);
    } catch (error) { toast(error.message || String(error)); }
  });
  $$(".tab").forEach((button) => button.addEventListener("click", () => switchTab(button.dataset.tab)));
}

window.addEventListener("error", (event) => {
  console.error("JS error: " + event.message + " @" + event.filename + ":" + event.lineno);
  toast("脚本错误：" + event.message);
});
window.addEventListener("unhandledrejection", (event) => {
  console.error("JS rejection: " + (event.reason && event.reason.message ? event.reason.message : event.reason));
});

window.XFOnState = function (stateName, message) {
  if (stateName === "connected") toast("加速已连接", true);
  if (stateName === "error") {
    const text = String(message || "").trim();
    toast(text ? "连接失败：" + (text.length > 140 ? text.slice(0, 140) + "…" : text) : "连接失败，请查看日志");
  }
  refresh();
};

async function boot() {
  bind();
  await refresh();
  window["set" + "Interval"](refresh, 2000);
  document.addEventListener("visibilitychange", () => {
    // 回到前台立即刷新一次，不用等下一个轮询周期。
    if (!document.hidden) refresh();
  });
}

boot();
