// 游戏库逻辑两端共用：唯一源在 shared/，由 npm run sync-shared 复制到 assets/www/shared/。
import { createApi } from "./shared/api-client.js";
import {
  escapeHtml, formatLatency, latencyTone, categoriesOf, filterGames, gameById,
  acceleratingGameId, accelerateScope, isAccelerating, chipHtml, rowItemHtml, currentNode,
  exitNodeName, isAutoMode, pickListHtml,
  formatDuration, sparklinePoints, networkText, accelUptime, formatTotalDuration, totalAccelMs,
} from "./shared/game-library.js";

const $ = (selector) => document.querySelector(selector);
const $$ = (selector) => Array.from(document.querySelectorAll(selector));
const api = createApi();
const state = { status: null, tab: "home", busy: false, games: [], scanning: false, gameCategory: "全部", gameQuery: "", pickedGame: null, accelScreenOpen: false, nodeSheetOpen: false, stopping: false, accelDismissed: false, connectedSince: 0, latencyHistory: [] };
let toastTimer = null;

function toast(message, ok = false) {
  const node = $("#toast");
  node.textContent = message;
  node.style.background = ok ? "rgba(14,159,110,.94)" : "rgba(16,24,40,.92)";
  node.classList.add("show");
  if (toastTimer) clearTimeout(toastTimer);
  toastTimer = setTimeout(() => node.classList.remove("show"), 3200);
}

const formatMs = (value) => formatLatency(value);
function formatTraffic(bytes) {
  const value = Number(bytes) || 0;
  if (value < 1024 * 1024) return Math.round(value / 1024) + " KB";
  if (value < 1024 * 1024 * 1024) return (value / 1024 / 1024).toFixed(1) + " MB";
  return (value / 1024 / 1024 / 1024).toFixed(2) + " GB";
}
const latencyClass = (value) => (latencyTone(value) === "none" ? "" : latencyTone(value));
// 选中节点优先；自动选择时用当前实际在用的（最低延迟）节点，否则出口节点会一直显示 "--"。
function currentLatency(status) {
  return currentNode(status)?.latency?.avg ?? null;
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
  $("#metricNode").textContent = exitNodeName(status);
  $("#metricLatency").textContent = formatMs(latency);
  $("#metricTraffic").textContent = formatTraffic((status.stats?.download || 0) + (status.stats?.upload || 0));

  $("#subWarning").hidden = Boolean(status.subscription?.count);
  $("#nodeCount").textContent = status.nodes.length + " 个";
  $("#subMeta").textContent = status.subscription?.count
    ? "已导入 " + status.subscription.count + " 个节点" + (status.subscription.format ? " · " + status.subscription.format : "")
    : "尚未导入";
  renderSubscriptions(status.subscriptions || []);
  const tested = status.settings?.lastTestAt;
  const progress = status.test;
  $("#testedText").textContent = progress?.running
    ? "正在测速 " + (progress.tested || 0) + "/" + (progress.total || 0) + " 个节点"
    : tested
      ? "上次测速 " + new Date(tested).toLocaleTimeString("zh-CN", { hour12: false }) + (progress?.alive ? " · 可用 " + progress.alive : "")
      : "尚未测速";
  $("#versionText").textContent = "v" + status.version;
  $("#coreText").textContent = status.core?.running ? ("mihomo " + (status.core.version ? "v" + status.core.version : "运行中")) : "未启动";
  $("#portText").textContent = String(status.settings?.mixedPort || 7890);

  // 节点选择统一成「节点行」：首页卡片、节点页、加速页抽屉都用 shared 里同一份 HTML。
  const nodeName = exitNodeName(status);
  $("#homeNodeName").textContent = nodeName;
  $("#homeNodeMode").textContent = isAutoMode(status) ? "自动" : "已锁定";
  $("#homeNodeBtn").disabled = busy || status.nodes.length === 0;

  // 加速范围不再是设置项：代理页/磁贴连全局，游戏页连单个游戏，这里只做展示。
  const activeScope = accelerateScope(status);
  const scopeModeText = $("#scopeMode");
  if (scopeModeText) scopeModeText.textContent = activeScope === "idle" ? "未连接" : activeScope === "game" ? "仅加速选中的游戏" : "全局代理";
  // 服务端历史版本可能把包名列表序列化成字符串，这里统一归一成数组，
  // 否则一次类型不符就会让整个 render 抛错，节点列表也跟着空白。
  const rawPicked = status.settings?.gamePackages;
  const picked = Array.isArray(rawPicked)
    ? rawPicked.filter((item) => typeof item === "string" && item)
    : typeof rawPicked === "string"
      ? rawPicked.split(",").map((item) => item.trim()).filter(Boolean)
      : [];
  // 进入游戏页时默认选中"当前正在加速的游戏"，没有就选上次记住的。
  if (!state.pickedGame) state.pickedGame = acceleratingGameId(status) || picked[0] || null;
  $("#gameCount").textContent = picked.length + " 个";
  $("#scopeHint").textContent = activeScope === "global"
    ? "当前是全局代理（代理页/磁贴开启），在这里点加速会改为只加速选中的游戏。"
    : activeScope === "game"
      ? "正在只加速选中的游戏，其它应用保持直连。"
      : "在这里加速只影响选中的那个游戏，其它应用保持直连；需要整机加速请去「代理」页。";
  $("#gameEmpty").hidden = state.games.some((game) => game.installed !== false);
  renderGames(picked);

  const list = $("#nodeList");
  const nodeKey = [
    status.nodes.map((node) => node.name + ":" + (node.latency?.avg ?? "") + ":" + (node.tested ? 1 : 0)).join(","),
    status.selected || "",
    isAutoMode(status) ? "auto" : "pinned",
  ].join("|");
  if (list.dataset.key !== nodeKey) {
    list.dataset.key = nodeKey;
    list.innerHTML = pickListHtml(status);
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
  renderCategories();
  const visible = filterGames(state.games, { query: state.gameQuery, category: state.gameCategory, installedOnly: true });
  // 只在内容真的变了才重建：两秒一次的轮询不该把点击态和滚动位置打散。
  const key = [
    visible.map((game) => game.id).join(","),
    state.pickedGame || "",
    acceleratingGameId(state.status) || "",
    accelerateScope(state.status),
  ].join("|");
  if (list.dataset.key === key) return;
  list.dataset.key = key;
  if (!visible.length) {
    list.innerHTML = "";
    $("#gameEmpty").hidden = false;
    $("#gameEmpty").textContent = state.games.length ? "没有匹配的游戏" : "还没有读取到游戏库，点右上角刷新";
    return;
  }
  $("#gameEmpty").hidden = true;
  list.innerHTML = visible.map((game) => rowItemHtml(game, {
    selected: state.pickedGame === game.id,
    accelerating: isAccelerating(state.status, game.id),
  })).join("");
}

function renderCategories() {
  const bar = $("#catBar");
  if (!bar) return;
  const categories = categoriesOf(state.games, { installedOnly: true });
  if (!categories.includes(state.gameCategory)) state.gameCategory = "全部";
  const key = categories.join("|") + "|" + state.gameCategory;
  if (bar.dataset.key === key) return;
  bar.dataset.key = key;
  bar.innerHTML = categories.map((category) => chipHtml(category, category === state.gameCategory)).join("");
}

function pickedGameEntry() {
  // 可能通过别处发起连接（例如磁贴还在加速），优先用真正在加速的那个游戏。
  const game = gameById(state.games, acceleratingGameId(state.status) || state.pickedGame);
  if (game) state.pickedGame = game.id;
  return game;
}

/** 已加速时长每秒自己走：状态轮询是 2 秒一次，靠轮询刷新会一跳一跳。 */
function updateAccelClock() {
  const node = $("#accelUptime");
  if (!node || !state.connectedSince) return;
  const text = formatDuration(accelUptime({ connected: true, connectedSince: state.connectedSince }));
  if (node.textContent !== text) node.textContent = text;
}

/** 加速页显隐统一走这里：顺便锁住底层页面的滚动（否则右缘会露出滚动条、滚轮穿透）。 */
function setAccelScreen(open) {
  const screen = $("#accelScreen");
  if (!screen) return;
  screen.hidden = !open;
  document.documentElement.classList.toggle("accel-open", Boolean(open));
}

function renderAccelScreen(status) {
  const screen = $("#accelScreen");
  if (!screen) return;
  // 全局代理不是"某个游戏在加速"，不该弹这个游戏的全屏加速页。
  const connected = accelerateScope(status) === "game";
  // 新一次连接开始时重置"已收起"，让加速成功后能自动展示；同一次会话内收起后保持关闭。
  if (connected && !state.wasConnected) {
    state.accelDismissed = false;
    state.latencyHistory = [];
  }
  state.wasConnected = connected;
  if (!connected) {
    setAccelScreen(false);
    state.connectedSince = 0;
    // 断开就把计时归零：下次加速从新的连接时刻开始。
    const clock = $("#accelUptime");
    if (clock) clock.textContent = "00:00:00";
    return;
  }
  // 累计加速时长：已结算总量 + 本次连接时长。
  const totalEl = $("#accelTotal");
  if (totalEl) totalEl.textContent = formatTotalDuration(totalAccelMs(state.status));
  // 已加速时刻以原生状态为准：网页重开、进程重建（磁贴发起的连接）都不会把计时清零。
  const since = Number(status.connectedSince) || 0;
  state.connectedSince = since || state.connectedSince || Date.now();
  if (state.games.length === 0 && !state.scanning) scanGames();
  const game = pickedGameEntry();
  if (game) {
    // 没有应用图标时用首字母色块：以前直接把 short（"原神"这种两个字）塞进 34px 的方框，
    // 会被挤成两行；这里只取一个字，并补上颜色，跟列表里的占位块保持一套观感。
    const icon = String(game.icon || "").trim();
    if (icon) {
      $("#accelIcon").className = "accel-head-icon";
      $("#accelIcon").style.removeProperty("--tone");
      $("#accelIcon").innerHTML = '<img src="' + escapeHtml(icon) + '" alt="" />';
    } else {
      const tone = /^#[0-9a-fA-F]{3,8}$/.test(String(game.tone || "")) ? game.tone : "#5b7cfa";
      $("#accelIcon").className = "accel-head-icon letter";
      $("#accelIcon").style.setProperty("--tone", tone);
      $("#accelIcon").textContent = String(game.short || game.name || "?").trim().slice(0, 1);
    }
    $("#accelGameName").textContent = game.name;
  }
  // 实时延迟 + 走势：每轮刷新记一个采样，折线只在有两点以上时才画。
  const latency = currentLatency(status);
  if (latency !== null && latency !== undefined) {
    state.latencyHistory = state.latencyHistory.concat(Math.max(0, Math.round(latency))).slice(-24);
  }
  const lat = $("#accelNodeLatency");
  lat.textContent = latency === null || latency === undefined ? "--" : String(Math.round(latency));
  lat.className = latencyClass(latency);
  const points = sparklinePoints(state.latencyHistory);
  $("#accelSpark").setAttribute("points", points);
  const chartHint = $("#accelChartHint");
  if (chartHint) {
    chartHint.textContent = points
      ? "采样 " + state.latencyHistory.length + " · 峰值 " + Math.max(...state.latencyHistory) + " ms"
      : "采样中…";
  }
  $("#accelNodeName").textContent = exitNodeName(status);
  // 网络类型读原生 ConnectivityManager 的结果；浏览器 API 只兜底，不再把「4G」当类型。
  const connection = navigator.connection || navigator.mozConnection || navigator.webkitConnection;
  $("#accelNetwork").textContent = networkText(status, connection);
  updateAccelClock();
  // 只有"还没展示过"时才自动打开；用户手动收起后保持关闭，避免反复横跳。
  if (!connected || state.stopping || state.accelDismissed) {
    state.accelScreenOpen = false;
    setAccelScreen(false);
  } else if (!state.accelScreenOpen) {
    setAccelScreen(true);
    state.accelScreenOpen = true;
  }
  if (state.nodeSheetOpen) renderNodeSheet(status);
}

/** 底部抽屉：HTML 来自 shared/pickListHtml，和电脑端弹窗完全同一份。 */
function renderNodeSheet(status) {
  const list = $("#nodeSheetList");
  if (!list) return;
  list.innerHTML = pickListHtml(status);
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

function pickGame(id) {
  const game = gameById(state.games, id);
  // 清单里的游戏即使没装也列出来（和电脑端一致），但不能拿一个不存在的包去建连。
  if (game && game.installed === false) {
    toast("本机没有安装「" + game.name + "」，装好后才能加速");
    return;
  }
  state.pickedGame = id;
  render();
}

/** 点“立即加速”：把该游戏设为唯一加速目标，切到“仅加速游戏”，然后拉起 VPN。 */
async function acceleratePicked() {
  const id = state.pickedGame;
  if (!id) return;
  const picked = gameById(state.games, id);
  if (!picked || picked.installed === false) {
    toast("请先安装这个游戏，再点加速");
    return;
  }
  try {
    // gamePackages 必须是数组，服务端按数组解析。
    // gamePackages 只存"要加速哪些游戏"，范围由入口决定，不再写 accelScope。
    await api("/api/settings", { gamePackages: [id] });
    const status = await api("/api/status");
    state.status = status;
    $("#gameList").dataset.key = "";
    render();
    state.accelDismissed = false;
    const gameName = gameById(state.games, id)?.name || "该游戏";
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
    render();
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
    $("#gameList").dataset.key = "";
    render();
    const installed = state.games.filter((game) => game.installed !== false).length;
    toast(installed ? "本机已安装 " + installed + " 款游戏" : "本机还没有安装游戏库内的游戏，可以先去应用商店装好游戏", installed > 0);
  } catch (error) {
    toast("读取游戏库失败：" + (error.message || String(error)));
  } finally {
    state.scanning = false;
    if (button) { button.disabled = false; button.textContent = "刷新"; }
  }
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
  $$("#scanGames").forEach((button) => button.addEventListener("click", scanGames));
  $("#accelClose").addEventListener("click", () => {
    setAccelScreen(false);
    state.accelScreenOpen = false;
    // 记住用户主动收起，轮询刷新时不要再自动弹出来。
    state.accelDismissed = true;
  });
  $("#accelStop").addEventListener("click", () => {
    // 立即收起界面并进入"结束中"，避免断开过程中被状态轮询重新弹出来。
    state.stopping = true;
    setAccelScreen(false);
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
  // 首页卡片与加速页「切换节点」打开同一个抽屉，节点页则直接把同一套节点行铺在页面上。
  const openNodeSheet = () => {
    state.nodeSheetOpen = true;
    $("#nodeSheet").hidden = false;
    renderNodeSheet(state.status || { nodes: [], selected: null });
  };
  const closeNodeSheet = () => {
    state.nodeSheetOpen = false;
    $("#nodeSheet").hidden = true;
  };
  $("#changeNode").addEventListener("click", openNodeSheet);
  $("#homeNodeBtn").addEventListener("click", openNodeSheet);
  $("#nodeList").addEventListener("click", (event) => {
    const row = event.target.closest("[data-node]");
    if (row) switchNode(row.dataset.node);
  });
  $("#nodeSheetList").addEventListener("click", (event) => {
    const row = event.target.closest("[data-node]");
    if (!row) return;
    // 选完立刻收起，和电脑端弹窗的行为保持一致。
    closeNodeSheet();
    switchNode(row.dataset.node);
  });
  $("#nodeSheetClose").addEventListener("click", closeNodeSheet);
  $("#nodeSheet").addEventListener("click", (event) => {
    if (event.target.id === "nodeSheet") closeNodeSheet();
  });
  $("#gameSearch").addEventListener("input", (event) => {
    state.gameQuery = event.target.value;
    render();
  });
  // 事件委托：列表和分类重建时不用重新绑监听。
  $("#gameList").addEventListener("click", (event) => {
    const row = event.target.closest("[data-game]");
    if (!row) return;
    const id = row.dataset.game;
    // 清单里的游戏即使没装也会列出来，但没装的不能选中、更不能拿空包名去建连。
    const game = gameById(state.games, id);
    if (game && game.installed === false) {
      toast("本机没有安装「" + game.name + "」，装好后才能加速");
      return;
    }
    state.pickedGame = id;
    // 照 biubiu：右侧胶囊就是加速入口；已在加速时变成「打开游戏」。
    if (event.target.closest(".row-action")) {
      if (isAccelerating(state.status, id)) nativeAction("launch:" + id);
      else acceleratePicked();
      return;
    }
    render();
  });
  $("#catBar").addEventListener("click", (event) => {
    const chip = event.target.closest("[data-category]");
    if (!chip) return;
    state.gameCategory = chip.dataset.category;
    render();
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
  // 支持 ?tab=games 这类深链：便于从磁贴/通知直接落页，也方便本地截图核对。
  const initialTab = new URLSearchParams(window.location.search).get("tab");
  if (initialTab && document.getElementById("page-" + initialTab)) switchTab(initialTab);
  await refresh();
  window["set" + "Interval"](refresh, 2000);
  // 计时器独立于状态轮询，秒针一秒一跳。
  window["set" + "Interval"](updateAccelClock, 1000);
  document.addEventListener("visibilitychange", () => {
    // 回到前台立即刷新一次，不用等下一个轮询周期。
    if (!document.hidden) refresh();
  });
}

boot();