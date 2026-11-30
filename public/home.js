const $ = (selector) => document.querySelector(selector);
const $$ = (selector) => Array.from(document.querySelectorAll(selector));

const state = {
  status: null,
  games: [],
  selectedId: localStorage.getItem("xf.selectedGame") || "",
  mode: "tun",
  query: "",
  category: "全部",
  busy: null,
  pendingAction: null,
  categorySignature: "",
  accelOpen: false,
  stopping: false,
  accelDismissed: false,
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

function selectedGame() {
  return state.games.find((game) => game.id === state.selectedId) || state.games[0] || null;
}

function selectedNode() {
  const status = state.status;
  if (!status) return null;
  if (status.selected) return status.nodes.find((node) => node.name === status.selected) || null;
  return status.nodes.filter((node) => node.latency && node.latency.avg !== null).sort((a, b) => a.latency.avg - b.latency.avg)[0] || null;
}

function renderHeader() {
  const status = state.status;
  if (!status) return;
  const connected = Boolean(status.connected);
  for (const id of ["globalStatus", "headStatus"]) {
    const node = document.getElementById(id);
    if (!node) continue;
    node.classList.toggle("on", connected);
    node.querySelector("span").textContent = connected ? "加速中" : "未加速";
  }
  const select = $("#nodeSelect");
  const signature = status.nodes.map((node) => node.name).join("\\u0001");
  if (select.dataset.signature !== signature) {
    const options = ['<option value="">自动选择（最低延迟）</option>'];
    for (const node of status.nodes) options.push('<option value="' + escapeHtml(node.name) + '">' + escapeHtml(node.name) + "</option>");
    select.innerHTML = options.join("");
    select.dataset.signature = signature;
  }
  if (document.activeElement !== select) select.value = status.selected || "";
  select.disabled = Boolean(state.busy || status.busy || status.warming);
  const activeNode = selectedNode();
  const latencyNode = $("#nodeLatency");
  latencyNode.textContent = formatMs(activeNode?.latency?.avg);
  latencyNode.className = latencyClass(activeNode?.latency?.avg);
  $("#subscriptionWarning").hidden = Boolean(status.subscription?.count);
  $("#permissionWarning").hidden = Boolean(status.core?.admin || state.mode !== "tun");
}

function renderSelected() {
  const game = selectedGame();
  const status = state.status;
  if (!game) {
    $("#selectedName").textContent = "选择游戏";
    $("#selectedMeta").textContent = "从下方游戏库选择要加速的游戏";
    $("#selectedPath").textContent = "--";
    $("#selectedIcon").src = "/icon.svg";
    return;
  }
  const connected = Boolean(status?.connected);
  const isActive = connected && status.activeGame?.id === game.id;
  $("#selectedIcon").src = game.icon || "/icon.svg";
  $("#selectedIcon").alt = game.name;
  $("#selectedName").textContent = game.name;
  $("#selectedMeta").textContent = game.category + " · " + (game.installed ? "已找到安装路径" : "未找到安装路径");
  $("#selectedPath").textContent = game.detectedPath || "未找到，点击开始加速后选择";
  $("#selectedPath").classList.toggle("missing", !game.detectedPath);
  const accelerate = $("#accelerateBtn");
  accelerate.textContent = isActive ? "停止加速" : connected && status.activeGame ? "切换加速" : "开始加速";
  accelerate.classList.toggle("disconnect", isActive);
  accelerate.disabled = Boolean(state.busy || status?.busy || status?.warming);
  $("#playBtn").disabled = Boolean(state.busy || status?.busy || status?.warming);
  $$("#modeToggle button").forEach((button) => button.classList.toggle("active", button.dataset.mode === state.mode));
}

function renderCategories() {
  const categories = ["全部", ...new Set(state.games.filter((game) => game.installed).map((game) => game.category))];
  const signature = categories.join("|");
  if (signature === state.categorySignature) return;
  state.categorySignature = signature;
  if (!categories.includes(state.category)) state.category = "全部";
  $("#categoryTabs").innerHTML = categories.map((category) => '<button class="category-tab ' + (category === state.category ? "active" : "") + '" data-category="' + escapeHtml(category) + '">' + escapeHtml(category) + "</button>").join("");
}

function visibleGames() {
  const query = state.query.trim().toLowerCase();
  // 只展示本机已经安装的游戏；没装的游戏不进入游戏库。
  return state.games.filter((game) => {
    if (!game.installed) return false;
    if (state.category !== "全部" && game.category !== state.category) return false;
    if (!query) return true;
    return (game.name + " " + game.category + " " + game.short).toLowerCase().includes(query);
  });
}

function renderGames() {
  renderCategories();
  const games = visibleGames();
  const installedCount = state.games.filter((game) => game.installed).length;
  $("#gameCount").textContent = games.length + " / " + installedCount;
  $("#libraryEmpty").hidden = games.length > 0;
  $("#gameGrid").innerHTML = games.map((game) => {
    const active = game.id === state.selectedId;
    return '<button class="game-card ' + (active ? "selected" : "") + '" data-game="' + escapeHtml(game.id) + '">'
      + '<img class="game-icon" src="' + escapeHtml(game.icon || "/icon.svg") + '" alt="" onerror="this.onerror=null;this.src=\'/icon.svg\'" />'
      + '<span class="game-info"><strong>' + escapeHtml(game.name) + "</strong><small>" + escapeHtml(game.category) + "</small></span>"
      + "</button>";
  }).join("");
}

function renderAccelScreen(status) {
  const screen = $("#accelScreen");
  if (!screen) return;
  // activeGame 只有"按游戏加速"时才有值；全局代理（代理页）不该弹游戏加速页。
  const connectedNow = Boolean(status?.connected) && Boolean(status?.activeGame);
  // 每次新连接（从未连接变为已连接）都重新展示一次全屏页。
  if (connectedNow && !state.wasConnected) state.accelDismissed = false;
  state.wasConnected = connectedNow;
  if (!connectedNow) {
    screen.hidden = true;
    state.accelOpen = false;
    const pill = $("#accelPill");
    if (pill) pill.hidden = true;
    return;
  }
  const game = state.games.find((item) => item.id === state.selectedId);
  $("#accelIcon").src = game?.icon || "/icon.svg";
  $("#accelGameName").textContent = game?.name || "加速中";
  const nodeName = status.selected || "自动选择（最低延迟）";
  $("#accelNodeName").textContent = nodeName;
  const node = status.nodes.find((item) => item.name === status.selected);
  const best = status.nodes.filter((item) => item.latency?.avg != null).sort((a, b) => a.latency.avg - b.latency.avg)[0];
  const latency = node?.latency?.avg ?? best?.latency?.avg ?? null;
  const latNode = $("#accelNodeLatency");
  latNode.textContent = latency == null ? "--" : Math.round(latency) + " ms";
  latNode.className = latency == null ? "" : latency < 100 ? "good" : latency < 200 ? "mid" : "bad";
  const picker = $("#accelNodeSelect");
  const signature = status.nodes.map((item) => item.name).join("\u0001");
  if (picker.dataset.signature !== signature) {
    picker.dataset.signature = signature;
    picker.innerHTML = '<option value="">自动选择（最低延迟）</option>' + status.nodes
      .map((item) => '<option value="' + escapeHtml(item.name) + '">' + escapeHtml(item.name) + "</option>").join("");
  }
  if (document.activeElement !== picker) picker.value = status.selected || "";
  // 和手机端一致：连上就展示；用户主动收起或正在结束时保持关闭。
  if (state.stopping || state.accelDismissed) {
    state.accelOpen = false;
    screen.hidden = true;
  } else {
    state.accelOpen = true;
    screen.hidden = false;
  }
  // 关闭全屏页后，主界面仍要能看到当前加速状态，并能点回来。
  const pill = $("#accelPill");
  if (pill) {
    pill.hidden = false;
    $("#accelPillGame").textContent = (game?.name || "加速中") + " · 加速中";
  }
}

function render() {
  renderHeader();
  renderSelected();
  renderGames();
  renderAccelScreen(state.status);
}

async function refreshStatus() {
  const status = await api("/api/status");
  state.status = status;
  if (status.settings?.mode) state.mode = status.settings.mode;
  render();
}

async function loadAll() {
  const [status, games] = await Promise.all([api("/api/status"), api("/api/games")]);
  state.status = status;
  state.games = games;
  if (status.settings?.mode) state.mode = status.settings.mode;
  // 未安装的游戏不再出现在库里，选中项也必须落在已安装的游戏上。
  const stored = state.games.find((game) => game.id === state.selectedId && game.installed);
  if (!stored) {
    const firstInstalled = state.games.find((game) => game.installed);
    state.selectedId = firstInstalled?.id || "";
    if (state.selectedId) localStorage.setItem("xf.selectedGame", state.selectedId);
  }
  render();
}

function selectGame(id) {
  state.selectedId = id;
  localStorage.setItem("xf.selectedGame", id);
  render();
}

function openPathModal(game, action) {
  state.pendingAction = action;
  $("#pathTitle").textContent = "选择「" + game.name + "」的安装路径";
  $("#pathText").textContent = "没有找到游戏的可执行文件，请选择 .exe 文件后继续。";
  $("#gamePathInput").value = game.detectedPath || "";
  $("#pathModal").hidden = false;
  window.setTimeout(() => $("#gamePathInput").focus(), 60);
}

function closePathModal() {
  $("#pathModal").hidden = true;
  state.pendingAction = null;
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
  if (status.connected && status.activeGame?.id === game.id) {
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
  await withBusy("connect", async () => {
    await api("/api/connect", {
      mode: state.mode,
      gameId: game.id,
      node: $("#nodeSelect").value || undefined,
    });
    // 加速成功后直接进入全屏加速页，和手机端一致。
    state.accelOpen = true;
    state.accelDismissed = false;
    toast(game.name + " 加速已开启", true);
  });
  if (state.status?.connected) {
    $("#accelScreen").hidden = false;
    renderAccelScreen(state.status);
  }
}

async function play() {
  const game = selectedGame();
  if (!game) return;
  if (!game.installed || !game.detectedPath) {
    openPathModal(game, "play");
    return;
  }
  await withBusy("launch", async () => {
    await api("/api/games/launch", { id: game.id });
    toast("正在启动 " + game.name, true);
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
    closePathModal();
    toast("游戏路径已保存", true);
    if (action === "accelerate") await accelerate();
    if (action === "play") await play();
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
    closePathModal();
    toast("游戏路径已保存", true);
    if (action === "accelerate") await accelerate();
    if (action === "play") await play();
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
  // 退出全屏加速页：只是收起界面，加速继续跑。
  const closeAccelScreen = () => {
    $("#accelScreen").hidden = true;
    state.accelOpen = false;
    state.accelDismissed = true;
  };
  // 只有关闭按钮和 Esc 能退出；点页面空白处不退出，避免误触。
  $("#accelClose").addEventListener("click", closeAccelScreen);
  $("#accelScreen").addEventListener("click", (event) => event.stopPropagation());
  window.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && state.accelOpen) closeAccelScreen();
  });
  $("#accelStop").addEventListener("click", async () => {
    // 立刻收起并标记"结束中"，避免刷新时又因为 connected 还是 true 而弹回来。
    state.stopping = true;
    state.accelOpen = false;
    $("#accelScreen").hidden = true;
    try {
      // api() 在没有 body 时会发 GET，断开接口只接受 POST。
      await api("/api/disconnect", {});
      toast("已结束加速", true);
    } catch (error) {
      toast(error.message);
    } finally {
      state.stopping = false;
      await refreshStatus();
      $("#accelScreen").hidden = true;
    }
  });
  $("#accelStartGame").addEventListener("click", async () => {
    // 启动游戏不影响加速：全屏页保持打开，加速状态继续。
    await play();
    state.accelOpen = true;
    $("#accelScreen").hidden = false;
    renderAccelScreen(state.status);
  });
  $("#accelPill").addEventListener("click", () => {
    if (!state.status?.connected) return;
    state.accelOpen = true;
    state.accelDismissed = false;
    $("#accelScreen").hidden = false;
    renderAccelScreen(state.status);
  });
  $("#accelNodeSelect").addEventListener("change", async (event) => {
    try {
      await api("/api/select", { node: event.target.value });
      await refreshStatus();
      toast(event.target.value ? "已切换到 " + event.target.value : "已切换为自动选择", true);
    } catch (error) { toast(error.message); }
  });
  $("#accelerateBtn").addEventListener("click", accelerate);
  $("#playBtn").addEventListener("click", play);
  $("#detectPathBtn").addEventListener("click", detectPath);
  $("#changePathBtn").addEventListener("click", () => {
    const game = selectedGame();
    if (game) openPathModal(game, null);
  });
  $$("#modeToggle button").forEach((button) => button.addEventListener("click", () => setMode(button.dataset.mode)));
  $("#gameGrid").addEventListener("click", (event) => {
    const card = event.target.closest("[data-game]");
    if (card) selectGame(card.dataset.game);
  });
  $("#categoryTabs").addEventListener("click", (event) => {
    const tab = event.target.closest("[data-category]");
    if (!tab) return;
    state.category = tab.dataset.category;
    renderGames();
  });
  $("#gameSearch").addEventListener("input", (event) => {
    state.query = event.target.value;
    renderGames();
  });
  $("#nodeSelect").addEventListener("change", async (event) => {
    try {
      await api("/api/select", { node: event.target.value });
      await refreshStatus();
      toast(event.target.value ? "已选择节点：" + event.target.value : "已切换为自动选择", true);
    } catch (error) {
      toast(error.message || String(error));
    }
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
