const $ = (selector) => document.querySelector(selector);
const $$ = (selector) => Array.from(document.querySelectorAll(selector));
const state = { status: null, tab: "home", busy: false, games: [], scanning: false, gameCategory: "全部", gameQuery: "", pickedGame: null, accelScreenOpen: false, nodeSheetOpen: false, stopping: false, accelDismissed: false };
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
  // 选中节点优先；自动选择时用当前实际在用的（最低延迟）节点，
  // 否则出口节点会一直显示 "--"。
  const picked = status.selected ? status.nodes.find((item) => item.name === status.selected) : null;
  if (picked?.latency?.avg != null) return picked.latency.avg;
  const best = status.nodes
    .filter((item) => item.latency && item.latency.avg != null)
    .sort((a, b) => a.latency.avg - b.latency.avg)[0];
  return best?.latency?.avg ?? null;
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

  // 加速范围不再是设置项：代理页/磁贴连全局，游戏页连单个游戏，这里只做展示。
  const activeScope = status.scope === "game" ? "game" : "global";
  const scopeModeText = $("#scopeMode");
  if (scopeModeText) scopeModeText.textContent = connected ? (activeScope === "game" ? "仅加速选中的游戏" : "全局代理") : "未连接";
  // 服务端历史版本可能把包名列表序列化成字符串，这里统一归一成数组，
  // 否则一次类型不符就会让整个 render 抛错，节点列表也跟着空白。
  const rawPicked = status.settings?.gamePackages;
  const picked = Array.isArray(rawPicked)
    ? rawPicked.filter((item) => typeof item === "string" && item)
    : typeof rawPicked === "string"
      ? rawPicked.split(",").map((item) => item.trim()).filter(Boolean)
      : [];
  $("#gameCount").textContent = picked.length + " 个";
  $("#scopeHint").textContent = connected && activeScope === "game"
    ? "正在只加速选中的游戏，其它应用保持直连"
    : "在这里加速只影响选中的那个游戏，其它应用保持直连；需要整机加速请去「代理」页。";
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
  renderAccelScreen(status);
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
  const key = state.games.length + "|" + pickedList.join(",") + "|" + state.gameCategory + "|" + state.gameQuery;
  renderCategories();
  const filtered = state.games.filter((game) => {
    if (state.gameCategory && state.gameCategory !== "全部" && game.category !== state.gameCategory) return false;
    const q = state.gameQuery.trim().toLowerCase();
    if (!q) return true;
    return game.name.toLowerCase().includes(q) || game.category.toLowerCase().includes(q);
  });
  if (list.dataset.key === key) { renderAccelBar(pickedList); return; }
  list.dataset.key = key;
  if (!filtered.length) {
    list.innerHTML = "";
    $("#gameEmpty").hidden = false;
    $("#gameEmpty").textContent = state.games.length ? "没有匹配的游戏" : "本机还没有安装游戏库内的游戏";
    renderAccelBar(pickedList);
    return;
  }
  $("#gameEmpty").hidden = true;
  // 卡片式图标栅格：图标用游戏首字 + 主题色，右下角标已安装。
  list.innerHTML = filtered.map((game) => {
    const active = pickedList.includes(game.id);
    const selected = state.pickedGame === game.id;
    // 图标用应用自带的官方图标；个别应用没有图标时退回首字色块。
    const icon = game.icon
      ? '<span class="game-icon"><img src="' + game.icon + '" alt="" /></span>'
      : '<span class="game-icon fallback" style="background:' + escapeHtml(game.tone || "#2563eb") + '">' + escapeHtml(game.short || game.name.slice(0, 1)) + '</span>';
    return '<button class="game-card' + (active ? " active" : "") + (selected ? " selected" : "") + '" data-id="' + escapeHtml(game.id) + '">' +
      icon +
      "<strong>" + escapeHtml(game.name) + "</strong>" +
      "<small>" + escapeHtml(game.category) + "</small>" +
      "</button>";
  }).join("");
  $$("#gameList .game-card").forEach((card) => {
    card.addEventListener("click", () => pickGame(card.dataset.id));
  });
  renderAccelBar(pickedList);
}

function renderCategories() {
  const bar = $("#catBar");
  if (!bar) return;
  const cats = ["全部"].concat(Array.from(new Set(state.games.map((game) => game.category))));
  const key = cats.join(",") + "|" + state.gameCategory;
  if (bar.dataset.key === key) return;
  bar.dataset.key = key;
  bar.innerHTML = cats.map((cat) => '<button class="cat-chip' + (state.gameCategory === cat ? " active" : "") + '" data-cat="' + escapeHtml(cat) + '">' + escapeHtml(cat) + "</button>").join("");
  $$("#catBar .cat-chip").forEach((chip) => {
    chip.addEventListener("click", () => {
      state.gameCategory = chip.dataset.cat;
      $("#gameList").dataset.key = "";
      render();
    });
  });
}

function renderAccelBar(pickedList) {
  const bar = $("#accelBar");
  if (!bar) return;
  const game = state.games.find((item) => item.id === state.pickedGame);
  if (!game) { bar.hidden = true; return; }
  bar.hidden = false;
  $("#accelName").textContent = game.name;
  // 只有"这次连接就是为这个游戏建立的"才算加速中；全局代理时 gamePackages 里
  // 仍留着上次选中的游戏，只看 connected 会把它误显示成正在加速。
  const gameScope = state.status?.scope === "game";
  const accelerating = Boolean(state.status?.connected) && gameScope && pickedList.includes(game.id);
  $("#accelState").textContent = accelerating
    ? "加速中 · 可以直接启动游戏"
    : state.status?.connected
      ? "当前是全局代理 · 点「立即加速」改为只加速此游戏"
      : "已安装 · 可加速";
  const btn = $("#accelBtn");
  // 加速成功后同一个位置变成「启动游戏」，这就是用户要的"开始游戏"入口。
  btn.textContent = accelerating ? "启动游戏" : "立即加速";
  btn.disabled = false;
  const stop = $("#stopBtn");
  if (stop) stop.hidden = !accelerating;
}

function pickedGameEntry() {
  // 可能通过别处发起连接（例如上次会话还在加速），优先用当前加速的勾选游戏。
  const picked = state.status?.settings?.gamePackages;
  const list = Array.isArray(picked) ? picked : [];
  const id = state.pickedGame || list[0] || null;
  if (id && !state.pickedGame) state.pickedGame = id;
  return state.games.find((item) => item.id === id) || null;
}

function renderAccelScreen(status) {
  const screen = $("#accelScreen");
  if (!screen) return;
  // 全局代理不是"某个游戏在加速"，不该弹这个游戏的全屏加速页。
  const connected = Boolean(status?.connected) && status?.scope === "game";
  // 新一次连接开始时重置"已收起"，让加速成功后能自动展示；同一次会话内收起后保持关闭。
  if (connected && !state.wasConnected) state.accelDismissed = false;
  state.wasConnected = connected;
  if (!connected) {
    screen.hidden = true;
    return;
  }
  if (state.games.length === 0 && !state.scanning) scanGames();
  const game = pickedGameEntry();
  if (game) {
    $("#accelIcon").innerHTML = game.icon
      ? '<img src="' + game.icon + '" alt="" />'
      : escapeHtml(game.short || game.name.slice(0, 1));
    $("#accelGameName").textContent = game.name;
    $("#accelSubtitle").textContent = "游戏流量已走加速通道";
  }
  const nodeName = status.selected || "自动选择（最低延迟）";
  $("#accelNodeName").textContent = nodeName;
  const latency = currentLatency(status);
  const lat = $("#accelNodeLatency");
  lat.textContent = formatMs(latency);
  lat.className = "accel-node-lat " + latencyClass(latency);
  $("#accelAuto").checked = Boolean(status.settings?.autoSelect);
  // 只有"还没展示过"时才自动打开；用户手动收起后保持关闭，避免反复横跳。
  if (!connected || state.stopping || state.accelDismissed) {
    state.accelScreenOpen = false;
    screen.hidden = true;
  } else if (!state.accelScreenOpen) {
    screen.hidden = false;
    state.accelScreenOpen = true;
  }
  if (state.nodeSheetOpen) renderNodeSheet(status);
}

function renderNodeSheet(status) {
  const list = $("#nodeSheetList");
  if (!list) return;
  const nodes = [...status.nodes].sort((a, b) => {
    const left = a.latency?.avg ?? Number.POSITIVE_INFINITY;
    const right = b.latency?.avg ?? Number.POSITIVE_INFINITY;
    return left - right;
  });
  const autoActive = !status.selected;
  list.innerHTML = '<button class="node-option' + (autoActive ? " active" : "") + '" data-node="">' +
    '<span><strong>自动选择</strong><small>实时测速，自动切最低延迟</small></span></button>' +
    nodes.map((node) => {
      const value = node.latency?.avg ?? null;
      const active = node.name === status.selected;
      return '<button class="node-option' + (active ? " active" : "") + '" data-node="' + escapeHtml(node.name) + '">' +
        '<span><strong>' + escapeHtml(node.name) + '</strong><small>' + escapeHtml(String(node.type).toUpperCase()) + '</small></span>' +
        '<em class="' + latencyClass(value) + '">' + (value === null ? "--" : Math.round(value) + " ms") + "</em></button>";
    }).join("");
  $$("#nodeSheetList .node-option").forEach((button) => {
    button.addEventListener("click", () => switchNode(button.dataset.node));
  });
}

async function switchNode(name) {
  try {
    state.status = await api("/api/select", { node: name });
    render();
    toast(name ? "已切换到 " + name : "已切换为自动选择", true);
  } catch (error) {
    toast(error.message || String(error));
  }
}

async function pickGame(id) {
  state.pickedGame = id;
  $("#gameList").dataset.key = "";
  render();
}

/** 点“立即加速”：把该游戏设为唯一加速目标，切到“仅加速游戏”，然后拉起 VPN。 */
async function acceleratePicked() {
  const id = state.pickedGame;
  if (!id) return;
  const button = $("#accelBtn");
  button.disabled = true;
  button.textContent = "启动中…";
  try {
    // gamePackages 必须是数组，服务端按数组解析。
    // gamePackages 只存"要加速哪些游戏"，范围由入口决定，不再写 accelScope。
    await api("/api/settings", { gamePackages: [id] });
    const status = await api("/api/status");
    state.status = status;
    $("#gameList").dataset.key = "";
    render();
    state.accelDismissed = false;
    const gameName = $("#accelName").textContent || "该游戏";
    if (status.connected) {
      // 已经连着（可能是全局代理），先断开，等状态回落再按游戏范围重连。
      state.pendingGameConnect = true;
      nativeAction("disconnect");
      toast("正在从当前连接切换到只加速 " + gameName + "…");
    } else {
      nativeAction("connect", "game");
      toast("正在为 " + gameName + " 建立加速…");
    }
    state.accelScreenOpen = false;
  } catch (error) {
    toast(error.message || String(error));
  } finally {
    button.disabled = false;
    render();
  }
}

async function toggleGame(id, pickedList) {
  const next = pickedList.includes(id) ? pickedList.filter((item) => item !== id) : pickedList.concat(id);
  try {
    state.status = await api("/api/settings", { gamePackages: next });
    render();
    toast(next.length ? "已加入 " + next.length + " 个游戏" : "已清空加速游戏", true);
  } catch (error) {
    toast(error.message || String(error));
  }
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
  if (button) { button.disabled = true; button.textContent = "刷新中…"; }
  try {
    const data = await api("/api/games");
    state.games = data.games || [];
    state.status = await api("/api/status");
    $("#gameList").dataset.signature = "";
    render();
    toast(state.games.length ? "本机已安装 " + state.games.length + " 款游戏" : "本机还没有安装游戏库内的游戏", state.games.length > 0);
  } catch (error) {
    toast("读取游戏库失败：" + (error.message || String(error)));
  } finally {
    state.scanning = false;
    if (button) { button.disabled = false; button.textContent = "刷新"; }
  }
}
function escapeHtml(value) {
  return String(value ?? "").replace(/[&<>"']/g, (char) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[char]));
}

async function refresh() {
  try {
    state.status = await api("/api/status");
    // 从全局连接切到游戏加速：断开完成后自动按 game 范围重连一次。
    if (!state.status.connected && state.pendingGameConnect) {
      state.pendingGameConnect = false;
      nativeAction("connect", "game");
    }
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

function nativeAction(action, scope) {
  try {
    const bridge = window.XFNative;
    const mode = scope === "game" ? "game" : "global";
    if (bridge) {
      if (action === "connect") bridge.connect(mode);
      else if (action === "disconnect") bridge.disconnect();
      else if (action === "check-update") bridge.checkUpdate();
      else if (action.startsWith("open:")) bridge.openUrl(action.substring(5));
      else if (action.startsWith("launch:")) bridge.launchGame(action.substring(7));
      return;
    }
    window.location.href = "xf://" + action + (action === "connect" ? "?scope=" + mode : "");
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
  // 代理页（VPN 圆圈）一键就是全局代理。
  nativeAction("connect", "global");
  toast("正在建立全局代理…");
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
  $("#accelClose").addEventListener("click", () => {
    $("#accelScreen").hidden = true;
    state.accelScreenOpen = false;
    // 记住用户主动收起，轮询刷新时不要再自动弹出来。
    state.accelDismissed = true;
  });
  $("#accelStop").addEventListener("click", () => {
    // 立即收起界面并进入"结束中"，避免断开过程中被状态轮询重新弹出来。
    state.stopping = true;
    $("#accelScreen").hidden = true;
    state.accelScreenOpen = false;
    nativeAction("disconnect");
    toast("正在结束加速…");
    window["set" + "Timeout"](() => {
      state.stopping = false;
      refresh();
    }, 4000);
  });
  $("#accelStartGame").addEventListener("click", () => {
    if (state.pickedGame) nativeAction("launch:" + state.pickedGame);
    else toast("请先在游戏页选择游戏");
  });
  $("#changeNode").addEventListener("click", () => {
    state.nodeSheetOpen = true;
    $("#nodeSheet").hidden = false;
    $("#nodeSheetList").dataset.key = "";
    renderNodeSheet(state.status || { nodes: [], selected: null });
  });
  $("#nodeSheetClose").addEventListener("click", () => {
    state.nodeSheetOpen = false;
    $("#nodeSheet").hidden = true;
  });
  $("#nodeSheet").addEventListener("click", (event) => {
    if (event.target.id === "nodeSheet") {
      state.nodeSheetOpen = false;
      $("#nodeSheet").hidden = true;
    }
  });
  $("#accelAuto").addEventListener("change", async (event) => {
    try {
      state.status = await api("/api/settings", { autoSelect: event.target.checked });
      render();
      toast(event.target.checked ? "已开启自动选择最低延迟" : "已关闭自动选择", true);
    } catch (error) {
      toast(error.message || String(error));
    }
  });
  $("#accelBtn").addEventListener("click", () => {
    const picked = state.status?.settings?.gamePackages;
    const pickedList = Array.isArray(picked) ? picked : [];
    if (state.status?.connected && state.status?.scope === "game" && state.pickedGame && pickedList.includes(state.pickedGame)) {
      nativeAction("launch:" + state.pickedGame);
    } else {
      acceleratePicked();
    }
  });
  $("#stopBtn").addEventListener("click", () => {
    nativeAction("disconnect");
    toast("正在断开…");
  });
  $("#gameSearch").addEventListener("input", (event) => {
    state.gameQuery = event.target.value;
    $("#gameList").dataset.key = "";
    render();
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