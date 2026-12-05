// 电脑端游戏库：布局照搬 biubiu（左游戏栏 + 右大图舞台），游戏库逻辑与手机端共用 shared/。
import { createApi } from "/shared/api-client.js";
import {
  formatLatency, latencyTone, categoriesOf, filterGames, selectGame, gameById, libraryCounts,
  acceleratingGameId, accelerateScope, isAccelerating, chipHtml, railItemHtml, currentNode,
  formatDuration, formatLoss, sparklinePoints, networkText, accelUptime,
  exitNodeName, isAutoMode, pickListHtml, needsAccelerateBeforeLaunch,
  formatTotalDuration, totalAccelMs, regionChipsHtml, regionSummary,
} from "/shared/game-library.js";

const $ = (selector) => document.querySelector(selector);
const $$ = (selector) => Array.from(document.querySelectorAll(selector));
const api = createApi();

const state = {
  status: null,
  games: [],
  selectedId: localStorage.getItem("xf.selectedGame") || "",
  mode: "tun",
  query: "",
  category: "全部",
  busy: null,
  pendingAction: null,
  pendingGameId: null,
  // 手动刷新游戏列表（重新扫描本机已安装的游戏）进行中。
  refreshing: false,
  // 后端游戏库轮次：后台扫描补进新游戏时会变，界面据此重新拉列表。
  gamesRevision: null,
  accelOpen: false,
  stopping: false,
  accelDismissed: false,
  // 连接成功那一刻（后端 connectedSince）；「已加速」每秒按它重算。
  connectedSince: 0,
  latencyHistory: [],
  // 首屏状态：loading 时骨架占位，error 时给重试入口，避免接口慢/挂掉时看到一片空白。
  loading: true,
  loadError: "",
  // 每款游戏上次选的区服（游戏 id → 区服 id），和本地记住的选中游戏一样存在浏览器里。
  regionByGame: readRegionPrefs(),
  // 后端给的区服明细（每个区服眼下有几条区内线路、哪个是直连）。
  regionData: null,
  regionLoading: false,
  // 上次拿到区服明细时的节点数：订阅导入/删除后节点数变了，明细里的线路数就过期了。
  regionNodeCount: null,
};

function readRegionPrefs() {
  try {
    const parsed = JSON.parse(localStorage.getItem("xf.gameRegions") || "{}");
    return parsed && typeof parsed === "object" ? parsed : {};
  } catch {
    return {};
  }
}

function saveRegionPref(gameId, regionId) {
  state.regionByGame = { ...state.regionByGame, [gameId]: regionId };
  try { localStorage.setItem("xf.gameRegions", JSON.stringify(state.regionByGame)); } catch {}
}

const formatMs = (value) => formatLatency(value);

/** 没有封面的游戏（国内网游/没抓到图的手游）用首字母色块，和列表里的占位一致。 */
function gameIconSrc(game) {
  if (!game) return "/icon.svg";
  if (game.icon) return game.icon;
  const tone = /^#[0-9a-fA-F]{3,8}$/.test(String(game.tone || "")) ? game.tone : "#5b7cfa";
  const label = String(game.short || game.name || "?").slice(0, 3);
  const svg = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">'
    + '<rect width="100" height="100" rx="22" fill="' + tone + '"/>'
    + '<text x="50" y="59" font-size="32" font-family="system-ui,-apple-system,sans-serif" font-weight="700" fill="#ffffff" text-anchor="middle">'
    + label.replace(/[<>&"']/g, "") + "</text></svg>";
  return "data:image/svg+xml;charset=utf-8," + encodeURIComponent(svg);
}
const latencyClass = (value) => (latencyTone(value) === "none" ? "none" : latencyTone(value));

let toastTimer = null;
function toast(message, ok = false) {
  const node = $("#toast");
  node.textContent = message;
  node.classList.toggle("ok", ok);
  node.classList.add("show");
  if (toastTimer) window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => node.classList.remove("show"), 5000);
}

function selectedGame() {
  return gameById(state.games, state.selectedId) || state.games.find((game) => game.installed) || null;
}

/**
 * 当前选中游戏的区服列表和选中的那个。
 * 明细来自 /api/games/regions（带每条区服眼下有几条区内线路）；还没拿到时先用游戏列表
 * 自带的 id/name，界面不用为了等一次请求先空着。
 */
function regionOf(game) {
  if (!game) return { regions: [], region: null };
  const detail = state.regionData && state.regionData.gameId === game.id ? state.regionData.regions : null;
  const regions = (detail && detail.length ? detail : game.regions || []).slice();
  if (!regions.length) return { regions: [], region: null };
  const saved = state.regionByGame[game.id] || (state.regionData?.gameId === game.id ? state.regionData.selected : "");
  return { regions, region: regions.find((item) => item.id === saved) || regions[0] };
}

async function ensureRegionData(gameId) {
  if (!gameId || (state.regionData && state.regionData.gameId === gameId) || state.regionLoading) return;
  state.regionLoading = true;
  try {
    const data = await api("/api/games/regions?id=" + encodeURIComponent(gameId));
    state.regionData = data;
    // 后端记着这款游戏上次用的区服：本机浏览器没存过就跟着它，两端不会各选各的。
    if (data.selected && !state.regionByGame[gameId]) saveRegionPref(gameId, data.selected);
    renderRegions();
    renderSelected();
  } catch {
    // 区服明细拿不到不影响主流程：列表自带的区服名还能显示，只是没有线路数。
  } finally {
    state.regionLoading = false;
  }
}

function regionHintText(region) {
  if (!region) return "";
  if (region.mode === "direct") return "国服直连最快：订阅里没有国内节点，走境外节点只会更慢";
  if (region.mode === "fallback") return "订阅里没有该区服的节点，加速会暂用延迟最低的线路";
  if (region.nodes) return "区内线路 " + region.nodes + " 条，自动选最低延迟";
  return "";
}

/**
 * 节点数变了（导入/删除订阅）就把区服明细作废重取：
 * 不然「国服 · 直连」会一直挂在那儿，即使订阅里已经有国内节点。
 */
function invalidateRegionDataOnNodeChange(status) {
  const count = Number(status?.nodeCount) || 0;
  if (state.regionNodeCount === null) {
    state.regionNodeCount = count;
    return;
  }
  if (count !== state.regionNodeCount) {
    state.regionNodeCount = count;
    state.regionData = null;
  }
}

/** 区服胶囊：没有区服数据的游戏（单机/社区服）整行不显示，维持原来的自动选路。 */
function renderRegions() {
  const row = $("#regionRow");
  const chips = $("#regionChips");
  const hint = $("#regionHint");
  if (!row || !chips || !hint) return;
  const game = selectedGame();
  const { regions, region } = regionOf(game);
  row.hidden = !regions.length;
  if (!regions.length) {
    chips.innerHTML = "";
    hint.textContent = "";
    return;
  }
  const signature = regions.map((item) => item.id + ":" + (item.mode || "") + ":" + (item.nodes ?? "")).join("|")
    + "|" + (region?.id || "");
  if (row.dataset.signature !== signature) {
    row.dataset.signature = signature;
    chips.innerHTML = regionChipsHtml(regions, { selectedId: region?.id || "" });
  }
  hint.textContent = regionHintText(region);
}

function renderHeader() {
  const status = state.status;
  if (!status) return;
  const connected = Boolean(status.connected);
  // 正在自动恢复（内核崩溃/线路失效后自愈）时如实告诉用户，
  // 不要一边显示"加速中"一边其实连不通。
  const recovering = Boolean(status.recovering);
  for (const id of ["globalStatus", "headStatus"]) {
    const node = document.getElementById(id);
    if (!node) continue;
    node.classList.toggle("on", connected && !recovering);
    const label = node.querySelector("span");
    if (label) label.textContent = recovering ? "正在自动恢复" : connected ? "加速中" : "未加速";
  }
  // 节点选择统一走弹窗（与手机端同一套节点行），顶栏只显示真实在用的线路名。
  const nodeName = exitNodeName(status);
  const pickerButton = $("#nodePickerBtn");
  $("#topNodeName").textContent = nodeName;
  pickerButton.title = "当前线路：" + nodeName + " · 点击切换";
  // 预热只是后台测速，节点选择不依赖测速结果：之前测速没完成时按钮是禁用的，
  // 打开程序后要好几分钟才能换线路（G4）。连不连接、选哪条线路都应该随时可点。
  pickerButton.disabled = Boolean(state.busy || status.busy);
  const node = currentNode(status);
  const latencyNode = $("#nodeLatency");
  latencyNode.textContent = formatMs(node?.latency?.avg);
  latencyNode.className = latencyClass(node?.latency?.avg);
  const statNode = $("#statNode");
  if (statNode) statNode.textContent = nodeName;
  const statLatency = $("#statLatency");
  if (statLatency) {
    statLatency.textContent = formatMs(node?.latency?.avg);
    statLatency.className = latencyClass(node?.latency?.avg);
  }
  $("#subscriptionWarning").hidden = Boolean(status.subscription?.count);
  $("#permissionWarning").hidden = Boolean(status.core?.admin || state.mode !== "tun");
}

function renderCategories() {
  const bar = $("#categoryTabs");
  // 列表只显示已安装的游戏，分类也只按这些游戏统计。
  const categories = categoriesOf(state.games, { installedOnly: true });
  if (!categories.includes(state.category)) state.category = "全部";
  const signature = categories.join("|") + "|" + state.category;
  if (bar.dataset.signature === signature) return;
  bar.dataset.signature = signature;
  bar.innerHTML = categories.map((category) => chipHtml(category, category === state.category)).join("");
}

function visibleGames() {
  return filterGames(state.games, { query: state.query, category: state.category, installedOnly: true });
}

function renderGames() {
  renderCategories();
  const grid = $("#gameGrid");
  const games = visibleGames();
  const counts = libraryCounts(state.games);
  $("#gameCount").textContent = counts.installed + " 款";
  const railCount = $("#railCount");
  if (railCount) railCount.textContent = String(counts.installed);
  const refreshBtn = $("#refreshGames");
  if (refreshBtn) {
    // 后台扫描或手动刷新期间转圈：用户点了要有反应，而不是怀疑按钮没生效。
    const scanning = Boolean(state.refreshing || state.status?.gamesScanning);
    refreshBtn.classList.toggle("spinning", scanning);
    refreshBtn.disabled = scanning;
    refreshBtn.title = scanning ? "正在扫描本机游戏…" : "重新扫描本机已安装的游戏";
  }
  const empty = $("#libraryEmpty");
  empty.hidden = games.length > 0 || state.loading;
  if (!games.length && !state.loading) {
    empty.textContent = state.loadError
      ? "无法连接本地服务：" + state.loadError
      : state.games.length ? "没有匹配的游戏" : "还没有检测到已安装的游戏";
    empty.classList.toggle("retry", Boolean(state.loadError));
  }
  // 首屏加载时给个骨架，别让左栏先空着再"啪"地跳出列表。
  grid.classList.toggle("skeleton", state.loading);
  if (state.loading && grid.dataset.signature !== "loading") {
    grid.dataset.signature = "loading";
    grid.innerHTML = Array.from({ length: 4 }, () => '<div class="rail-skeleton"><span></span></div>').join("");
  }
  // 只在内容真的变化时重建：2.5 秒一次的轮询不该打断悬停/点击和图标加载。
  const signature = [
    games.map((game) => game.id).join(","),
    state.selectedId || "",
    acceleratingGameId(state.status) || "",
  ].join("|");
  if (grid.dataset.signature === signature) return;
  grid.dataset.signature = signature;
  grid.innerHTML = games.map((game) => railItemHtml(game, {
    selected: game.id === state.selectedId,
    accelerating: isAccelerating(state.status, game.id),
  })).join("");
}

function renderSelected() {
  const game = selectedGame();
  const status = state.status;
  const accelerate = $("#accelerateBtn");
  const label = accelerate.querySelector("span");
  if (!game) {
    $("#selectedName").textContent = "选择游戏";
    $("#selectedMeta").textContent = "还没有检测到已安装的游戏";
    $("#selectedPath").textContent = "--";
    $("#selectedPath").classList.add("missing");
    $("#selectedIcon").src = "/icon.svg";
    $("#selectedPanel").style.removeProperty("--art");
    label.textContent = "开始加速";
    accelerate.disabled = true;
    $("#playBtn").disabled = true;
    renderRegions();
    return;
  }
  if (game.id !== state.selectedId) {
    state.selectedId = game.id;
    localStorage.setItem("xf.selectedGame", game.id);
  }
  const scope = accelerateScope(status);
  const accelerating = isAccelerating(status, game.id);
  $("#selectedIcon").src = gameIconSrc(game);
  $("#selectedIcon").alt = game.name;
  // 照 biubiu 的做法，用当前游戏大图给舞台垫一层模糊底纹。
  $("#selectedPanel").style.setProperty("--art", "url('" + gameIconSrc(game) + "')");
  $("#selectedName").textContent = game.name;
  $("#selectedMeta").textContent = game.category + " · " + (game.installed ? "已找到安装路径" : "本机未安装 · 可手动指定路径");
  const pathNode = $("#selectedPath");
  pathNode.textContent = game.detectedPath || "未找到，点击开始加速后选择";
  pathNode.classList.toggle("missing", !game.detectedPath);
  accelerate.classList.toggle("disconnect", accelerating);
  const { region } = regionOf(game);
  // 国服又没有国内节点：直连最快。按钮文案直接说「无需加速」，别让用户以为点了会走节点。
  const needless = region?.mode === "direct" && !accelerating;
  // 全局代理在跑时点这里是"切换为只加速此游戏"，文案要跟行为一致。
  label.textContent = accelerating ? "结束加速" : needless ? "无需加速" : scope === "idle" ? "开始加速" : "切换加速";
  // 启动预热只是后台测速，后端本来就允许预热期间建连（connect 会接管），
  // 之前把主按钮一并禁用，用户打开程序后要等全部节点测完才能加速（G1）。
  accelerate.disabled = Boolean(state.busy || status?.busy);
  $("#playBtn").disabled = Boolean(state.busy || status?.busy);
  $$("#modeToggle button").forEach((button) => button.classList.toggle("active", button.dataset.mode === state.mode));
  const statMode = $("#statMode");
  if (statMode) statMode.textContent = state.mode === "tun" ? "TUN 模式" : "系统代理";
  renderRegions();
  // 有区服的才去取线路数：单机/社区服游戏没有区服，不必每换一次游戏就多发一次请求。
  if (game.regions && game.regions.length) ensureRegionData(game.id);
}

/** 已加速时长每秒自己走：状态轮询是 2.5 秒一次，靠轮询刷新会一跳一跳。 */
function updateAccelClock() {
  if (!state.connectedSince) return;
  const text = formatDuration(accelUptime({ connected: true, connectedSince: state.connectedSince }));
  for (const id of ["accelUptime", "accelUptimeRow"]) {
    const el = document.getElementById(id);
    if (el && el.textContent !== text) el.textContent = text;
  }
}

/** 加速页显隐统一走这里：顺便锁住底层页面的滚动。 */
function setAccelScreen(open) {
  $("#accelScreen").hidden = !open;
  document.documentElement.classList.toggle("accel-open", Boolean(open));
}

function renderAccelScreen(status) {
  const screen = $("#accelScreen");
  if (!screen) return;
  // 只有"按游戏加速"才进全屏页；全局代理在代理页看，不弹这里。
  const activeId = acceleratingGameId(status);
  const connectedNow = Boolean(activeId);
  if (connectedNow && !state.wasConnected) {
    state.accelDismissed = false;
    state.latencyHistory = [];
  }
  state.wasConnected = connectedNow;
  const pill = $("#accelPill");
  if (!connectedNow) {
    setAccelScreen(false);
    state.accelOpen = false;
    state.connectedSince = 0;
    // 断开就把计时归零：下次加速从新的连接时刻开始，不会先把上一轮的读数闪一下。
    for (const id of ["accelUptime", "accelUptimeRow"]) {
      const el = document.getElementById(id);
      if (el) el.textContent = "00:00:00";
    }
    if (pill) pill.hidden = true;
    return;
  }
  // 已加速时刻以后端为准：改设置重启内核、重开窗口都不会把计时清零。
  const since = Number(status.connectedSince) || 0;
  if (since) state.connectedSince = since;
  else if (!state.connectedSince) state.connectedSince = Date.now();
  // 这里必须用"正在加速的游戏"，不能用列表里当前选中的游戏。
  const game = gameById(state.games, activeId);
  $("#accelIcon").src = gameIconSrc(game);
  $("#accelGameName").textContent = game?.name || "加速中";
  $("#accelNodeName").textContent = exitNodeName(status);
  // 累计加速时长：已结算总量 + 本次连接时长，每秒跟着计时器一起刷新。
  const totalRow = $("#accelTotalRow");
  if (totalRow) totalRow.textContent = formatTotalDuration(totalAccelMs(status));
  const modeTag = $("#accelNodeMode");
  if (modeTag) modeTag.textContent = isAutoMode(status) ? "自动" : "已锁定";
  // 区服展示放在连接信息里：用户随时能看到这次加速对应的是哪个服、几条区内线路。
  const regionTag = $("#accelRegion");
  if (regionTag) regionTag.textContent = regionSummary(status) || "—";
  // 系统代理只转发 TCP：游戏联机的 UDP 流量根本不过内核，按区服加速在联机对局里等于没开。
  const udpHint = $("#accelUdpHint");
  if (udpHint) udpHint.hidden = !(state.mode === "system" && Boolean(status.region));
  const active = currentNode(status);
  const latency = active?.latency?.avg ?? null;
  if (latency != null) {
    state.latencyHistory = state.latencyHistory.concat(Math.round(latency)).slice(-24);
  }
  const latNode = $("#accelLatency");
  latNode.textContent = latency == null ? "--" : String(Math.round(latency));
  latNode.className = latencyClass(latency);
  $("#accelLoss").textContent = formatLoss(active?.latency?.loss);
  const points = sparklinePoints(state.latencyHistory);
  $("#accelSpark").setAttribute("points", points);
  const chartHint = $("#accelChartHint");
  if (chartHint) {
    chartHint.textContent = points
      ? "采样 " + state.latencyHistory.length + " · 峰值 " + Math.max(...state.latencyHistory) + " ms"
      : "采样中…";
  }
  // 顶栏与左栏是两处显示，两个 id 都要更新（拆开前它们重复使用同一个 id，后者永远停在初始值）。
  // 网络类型读后端识别的真实网卡类型；浏览器 API 只兜底，不再把 effectiveType（4G）当类型。
  const networkLabelText = networkText(status, navigator.connection);
  for (const id of ["accelNetwork", "accelNetworkRow"]) {
    const el = document.getElementById(id);
    if (el) el.textContent = networkLabelText;
  }
  updateAccelClock();
  if (state.stopping || state.accelDismissed) {
    state.accelOpen = false;
    setAccelScreen(false);
  } else {
    state.accelOpen = true;
    setAccelScreen(true);
  }
  if (pill) {
    pill.hidden = false;
    $("#accelPillGame").textContent = (game?.name || "加速中") + " · 加速中";
  }
}

/** 节点选择面板：HTML 由 shared/pickListHtml 生成，和手机端抽屉完全同一份。 */
function renderNodePicker(status) {
  const list = $("#nodePickerList");
  if (!list) return;
  const test = status?.test;
  // 测速进度放在列表最上面：178 个节点一轮只要十几秒，用户能看到数字在涨，不会误以为没测。
  const progress = test && (test.running || test.tested)
    ? '<div class="pick-progress">'
      + (test.running ? "正在测速 " : "最近一轮 ")
      + (test.tested || 0) + "/" + (test.total || 0) + " 个节点"
      + (test.alive ? " · 可用 " + test.alive : "")
      + "</div>"
    : "";
  list.innerHTML = progress + pickListHtml(status);
}

function render() {
  renderHeader();
  renderSelected();
  renderGames();
  renderAccelScreen(state.status);
}

async function refreshStatus() {
  // 首页只需要"当前节点/延迟/连接状态"，用紧凑模式轮询：
  // 178 个节点时完整状态约 27KB，每 2.5 秒传一次纯属浪费。
  const status = await api("/api/status?compact=1");
  state.status = status;
  if (status.settings?.mode) state.mode = status.settings.mode;
  invalidateRegionDataOnNodeChange(status);
  // 后台全量扫描会把新装的游戏（经 HoYoPlay 装的绝区零国际服这类）补进列表：
  // 轮次变了就重新拉一次，窗口一直开着也能自己出现，不用等用户点刷新。
  const revision = Number(status.gamesRevision) || 0;
  if (state.gamesRevision === null) state.gamesRevision = revision;
  else if (revision !== state.gamesRevision) {
    state.gamesRevision = revision;
    try { await loadGames(); } catch {}
  }
  render();
}

/** 接住一次 /api/games 结果：记住的选择失效（卸载/换机）就回退到第一款可用游戏。 */
function applyGames(list) {
  state.games = Array.isArray(list) ? list : list.games || [];
  state.selectedId = selectGame(state.games, state.selectedId);
  if (state.selectedId) localStorage.setItem("xf.selectedGame", state.selectedId);
}

async function loadGames() {
  applyGames(await api("/api/games"));
}

async function loadAll() {
  const [status, games] = await Promise.all([api("/api/status"), api("/api/games")]);
  state.status = status;
  applyGames(games);
  if (status.settings?.mode) state.mode = status.settings.mode;
  state.gamesRevision = Number(status.gamesRevision) || 0;
  invalidateRegionDataOnNodeChange(status);
  render();
}

/**
 * 刷新游戏列表：后端清掉注册表/全盘目录/本机扫描缓存后重新全量扫描。
 * 只有全量扫描会去查注册表与启动器目录，没走 Steam 的二游（绝区零国际服）靠它才认得到。
 */
async function refreshGameList() {
  if (state.refreshing) return;
  state.refreshing = true;
  render();
  const before = new Set(state.games.map((game) => game.id));
  try {
    applyGames(await api("/api/games/refresh", {}));
    state.loadError = "";
    const added = state.games.filter((game) => game.installed && !before.has(game.id));
    if (added.length) toast("已刷新列表，新发现：" + added.map((game) => game.name).join("、"), true);
    else toast("已刷新列表：本机已安装 " + libraryCounts(state.games).installed + " 款游戏", true);
  } catch (error) {
    toast("刷新列表失败：" + (error.message || error));
  } finally {
    state.refreshing = false;
    render();
    try { await refreshStatus(); } catch {}
  }
}

function selectGameById(id) {
  state.selectedId = id;
  localStorage.setItem("xf.selectedGame", id);
  render();
  // 选中的游戏可能在左栏滚动区外，滚进来但不改动页面整体滚动。
  const item = document.querySelector('.rail-item.selected');
  if (item) item.scrollIntoView({ block: "nearest" });
}

function openPathModal(game, action) {
  state.pendingAction = action;
  // 记住弹窗是为哪个游戏打开的：保存路径后要接着对同一个游戏加速/启动，
  // 不能用左栏当时的高亮项（用户可能只是先点了别处）。
  state.pendingGameId = game?.id || null;
  $("#pathTitle").textContent = "选择「" + game.name + "」的安装路径";
  $("#pathText").textContent = "没有找到游戏的可执行文件，请选择 .exe 文件后继续。";
  $("#gamePathInput").value = game.detectedPath || "";
  $("#pathModal").hidden = false;
  window.setTimeout(() => $("#gamePathInput").focus(), 60);
}

function closePathModal() {
  $("#pathModal").hidden = true;
  state.pendingAction = null;
  state.pendingGameId = null;
}

function applyPathResult(result) {
  const game = state.games.find((item) => item.id === result.gameId);
  if (game) {
    game.installed = true;
    game.detectedPath = result.path;
  }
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

async function accelerate() {
  const game = selectedGame();
  const status = state.status;
  if (!game || !status) return;
  if (isAccelerating(status, game.id)) {
    await withBusy("disconnect", async () => {
      await api("/api/disconnect", {});
      toast("已停止加速", true);
    });
    return;
  }
  if (!status.subscription?.count) {
    toast("还没有节点订阅，请先到设置里导入订阅链接。");
    return;
  }
  if (!game.installed || !game.detectedPath) {
    openPathModal(game, "accelerate");
    return;
  }
  const { region } = regionOf(game);
  // 国内服 + 订阅里没有国内节点：直连就是最优解，不建连也不假装在加速。
  if (region?.mode === "direct") {
    toast(region.name + " 直连最快：订阅里没有国内节点，无需加速，点「开始游戏」直接启动即可。");
    return;
  }
  await withBusy("connect", async () => {
    // 用哪条线路由「选择节点」记住（自动或锁定），连接本身不再传 node；区服决定候选节点。
    await api("/api/connect", { mode: state.mode, gameId: game.id, region: region?.id || "" });
    state.accelOpen = true;
    state.accelDismissed = false;
    toast(game.name + (region ? "（" + region.name + "）" : "") + " 加速已开启", true);
  });
  if (state.status?.connected) {
    setAccelScreen(true);
    renderAccelScreen(state.status);
  }
}

/**
 * 「开始游戏 / 打开游戏」：没加速时先按这个游戏建连（顺带把本地代理带起来），再启动游戏；
 * 已经加速（游戏分流或全局代理）就只启动游戏，不改当前加速范围（F2/F3）。
 * targetId 用来指定要启动的游戏：加速页上的按钮必须启动「正在加速的那个」，
 * 而不是左栏当前高亮的那一行（两者可以不一样）。
 */
async function play(targetId) {
  const game = gameById(state.games, targetId) || selectedGame();
  if (!game) return;
  if (!game.installed || !game.detectedPath) {
    openPathModal(game, "play");
    return;
  }
  const { region } = regionOf(game);
  await withBusy("launch", async () => {
    // 轮询有 2.5 秒间隔，点之前先取一次最新状态，别把"其实已经连上"当成没加速。
    let status = state.status;
    try {
      status = await api("/api/status");
      state.status = status;
    } catch {}
    const needsConnect = needsAccelerateBeforeLaunch(status);
    let startedAcceleration = false;
    let warning = "";
    if (needsConnect && !status?.subscription?.count) {
      warning = "还没有导入节点订阅，本次只启动游戏，没有加速";
    } else if (needsConnect && region?.mode === "direct") {
      warning = region.name + " 直连最快（订阅里没有国内节点），本次只启动游戏";
    } else if (needsConnect) {
      try {
        await api("/api/connect", { mode: state.mode, gameId: game.id, region: region?.id || "" });
        startedAcceleration = true;
      } catch (error) {
        warning = error.code === "ELEVATION_REQUIRED"
          ? "TUN 模式需要管理员权限，加速没开起来，本次只启动游戏"
          : error.code === "REGION_DIRECT"
            ? error.message + "，本次只启动游戏"
            : "加速没开起来（" + (error.message || error) + "），本次只启动游戏";
      }
    }
    await api("/api/games/launch", { id: game.id });
    if (warning) toast(warning);
    else if (startedAcceleration) toast("已加速" + (region ? "（" + region.name + "）" : "") + "，正在启动 " + game.name, true);
    else toast("正在启动 " + game.name, true);
  });
}

async function savePath() {
  const game = selectedGame();
  if (!game) return;
  const value = $("#gamePathInput").value.trim();
  if (!value) return toast("请填写游戏可执行文件路径");
  try {
    const result = await api("/api/games/path", { id: game.id, path: value });
    applyPathResult(result);
    const action = state.pendingAction;
    const targetId = state.pendingGameId || game.id;
    closePathModal();
    toast("游戏路径已保存", true);
    if (action === "accelerate") await accelerate();
    if (action === "play") await play(targetId);
  } catch (error) {
    toast(error.message || String(error));
  }
}

async function browsePath() {
  const game = selectedGame();
  if (!game) return;
  try {
    const result = await api("/api/games/browse", { id: game.id });
    if (result.cancelled) return;
    applyPathResult(result);
    const action = state.pendingAction;
    const targetId = state.pendingGameId || game.id;
    closePathModal();
    toast("游戏路径已保存", true);
    if (action === "accelerate") await accelerate();
    if (action === "play") await play(targetId);
  } catch (error) {
    toast(error.message || String(error));
  }
}

async function detectPath() {
  const game = selectedGame();
  if (!game) return;
  try {
    const result = await api("/api/games/detect", { id: game.id });
    applyPathResult(result);
    toast("已自动找到安装路径", true);
  } catch (error) {
    if (error.code === "GAME_PATH_REQUIRED") openPathModal(game, null);
    else toast(error.message || String(error));
  }
}

async function setMode(mode) {
  state.mode = mode;
  render();
  try {
    await api("/api/settings", { mode });
    toast(mode === "tun" ? "已切换为 TUN 模式" : "已切换为系统代理模式", true);
    await refreshStatus();
  } catch (error) {
    toast(error.message || String(error));
  }
}

function bind() {
  const closeAccelScreen = () => {
    setAccelScreen(false);
    state.accelOpen = false;
    state.accelDismissed = true;
  };
  $("#accelClose").addEventListener("click", closeAccelScreen);
  $("#accelScreen").addEventListener("click", (event) => event.stopPropagation());
  window.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && state.accelOpen) closeAccelScreen();
  });
  $("#accelStop").addEventListener("click", async () => {
    state.stopping = true;
    state.accelOpen = false;
    setAccelScreen(false);
    try {
      await api("/api/disconnect", {});
      toast("已结束加速", true);
    } catch (error) {
      toast(error.message);
    } finally {
      state.stopping = false;
      await refreshStatus();
      setAccelScreen(false);
    }
  });
  $("#accelStartGame").addEventListener("click", async () => {
    // 加速页显示的是「正在加速的游戏」，按钮必须启动它，不能跟着左栏选择走。
    await play(acceleratingGameId(state.status));
    state.accelOpen = true;
    setAccelScreen(true);
    renderAccelScreen(state.status);
  });
  $("#accelPill").addEventListener("click", () => {
    if (accelerateScope(state.status) !== "game") return;
    state.accelOpen = true;
    state.accelDismissed = false;
    setAccelScreen(true);
    renderAccelScreen(state.status);
  });
  /**
   * 打开节点弹窗：必须用「完整状态」渲染。
   * 首页轮询走 compact=1，节点只剩 name + latency，type/server/tested 都没有，
   * 直接拿它渲染会得到一列空的类型与地址，测过但不可用的节点也不会标「不可用」。
   */
  const openNodePicker = async () => {
    let status = state.status;
    try {
      status = await api("/api/status");
      state.status = status;
    } catch (error) {
      // 拉不到完整状态时别装作正常：节点行会缺类型/地址，要先告诉用户。
      toast("读取节点列表失败：" + (error.message || error));
    }
    renderNodePicker(status);
    $("#nodeModal").hidden = false;
  };
  $("#openNodePicker").addEventListener("click", openNodePicker);
  $("#nodePickerBtn").addEventListener("click", openNodePicker);
  $("#closeNodeModal").addEventListener("click", () => { $("#nodeModal").hidden = true; });
  $("#nodeModal").addEventListener("click", (event) => {
    if (event.target === $("#nodeModal")) $("#nodeModal").hidden = true;
  });
  $("#nodePickerList").addEventListener("click", async (event) => {
    const row = event.target.closest("[data-node]");
    if (!row) return;
    try {
      await api("/api/select", { node: row.dataset.node });
      $("#nodeModal").hidden = true;
      await refreshStatus();
      toast(row.dataset.node ? "已切换到 " + row.dataset.node : "已切换为自动选择", true);
    } catch (error) {
      toast(error.message || String(error));
    }
  });
  $("#accelerateBtn").addEventListener("click", accelerate);
  $("#playBtn").addEventListener("click", play);
  $("#regionChips").addEventListener("click", async (event) => {
    const chip = event.target.closest("[data-region]");
    const game = selectedGame();
    if (!chip || !game) return;
    saveRegionPref(game.id, chip.dataset.region);
    renderSelected();
    const { region } = regionOf(game);
    if (!region) return;
    // 正在按这款游戏加速时换区服要真的重连：配置里的分流域名和候选节点都跟着区服走，
    // 只改界面文字等于骗人。
    if (isAccelerating(state.status, game.id)) {
      if (region.mode === "direct") {
        toast(region.name + " 没有可用节点，本次不切换加速（仍按当前线路）。");
        return;
      }
      await withBusy("connect", async () => {
        await api("/api/connect", { mode: state.mode, gameId: game.id, region: region.id });
        toast("已按「" + region.name + "」重新加速", true);
      });
      return;
    }
    toast("已选择区服：" + region.name + (regionHintText(region) ? " · " + regionHintText(region) : ""), true);
  });
  $("#detectPathBtn").addEventListener("click", detectPath);
  $("#changePathBtn").addEventListener("click", () => {
    const game = selectedGame();
    if (game) openPathModal(game, null);
  });
  $$("#modeToggle button").forEach((button) => button.addEventListener("click", () => setMode(button.dataset.mode)));
  // 事件委托：游戏栏重建时不需要重新绑监听。
  $("#gameGrid").addEventListener("click", (event) => {
    const card = event.target.closest("[data-game]");
    if (card) selectGameById(card.dataset.game);
  });
  $("#refreshGames").addEventListener("click", refreshGameList);
  $("#categoryTabs").addEventListener("click", (event) => {
    const chip = event.target.closest("[data-category]");
    if (!chip) return;
    state.category = chip.dataset.category;
    renderGames();
  });
  $("#gameSearch").addEventListener("input", (event) => {
    state.query = event.target.value;
    renderGames();
  });
  $("#closePathModal").addEventListener("click", closePathModal);
  $("#cancelPathBtn").addEventListener("click", closePathModal);
  $("#savePathBtn").addEventListener("click", savePath);
  $("#browseGameBtn").addEventListener("click", browsePath);
  $("#gamePathInput").addEventListener("keydown", (event) => { if (event.key === "Enter") savePath(); });
  $("#pathModal").addEventListener("click", (event) => { if (event.target === $("#pathModal")) closePathModal(); });
}

async function boot() {
  bind();
  try {
    await loadAll();
    state.loading = false;
    state.loadError = "";
  } catch (error) {
    state.loading = false;
    state.loadError = error.message || String(error);
    toast("无法连接本地服务：" + error.message);
  }
  render();
  // 本地后端没起来时，用户重试一下就能恢复，不必重启程序。
  $("#libraryEmpty")?.addEventListener("click", async () => {
    if (!state.loadError) return;
    state.loading = true;
    state.loadError = "";
    render();
    try { await loadAll(); state.loadError = ""; } catch (error) { state.loadError = error.message || String(error); }
    state.loading = false;
    render();
  });
  const poll = async () => {
    try { await refreshStatus(); } catch {}
    window.setTimeout(poll, 2500);
  };
  window.setTimeout(poll, 2500);
  window.setInterval(updateAccelClock, 1000);
}

boot();