const $ = (selector) => document.querySelector(selector);
const $$ = (selector) => Array.from(document.querySelectorAll(selector));

const state = {
  status: null,
  filter: "",
  localBusy: null,
  logsClearedAt: 0,
  logsKey: "",
  pendingMode: null,
  // 用户动过订阅输入框之后，轮询不再拿已保存的链接覆盖它。
  subUrlDirty: false,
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

function renderSubscriptions(list) {
  const box = $("#subList");
  if (!box) return;
  const signature = list.map((item) => item.id + ":" + item.count + ":" + item.importedAt).join("|");
  if (box.dataset.signature === signature) return;
  box.dataset.signature = signature;
  if (!list.length) {
    box.innerHTML = "";
    return;
  }
  box.innerHTML = list.map((item) => (
    '<div class="sub-row" data-id="' + item.id + '">' +
    '<div class="sub-row-main"><strong>' + escapeHtml(item.name || ("订阅 " + item.id)) + '</strong>' +
    '<small>' + escapeHtml(item.url || "本地节点") + '</small></div>' +
    '<span class="sub-count">' + item.count + " 个</span>" +
    '<button class="link-btn sub-refresh" type="button" data-id="' + item.id + '">刷新</button>' +
    '<button class="link-btn sub-remove" type="button" data-id="' + item.id + '">删除</button>' +
    "</div>"
  )).join("");
  $$(".sub-remove").forEach((button) => button.addEventListener("click", async () => {
    if (!window.confirm("删除这个订阅？它的节点会一起移除。")) return;
    await withBusy("subscription", async () => {
      await api("/api/subscriptions/remove", { id: Number(button.dataset.id) });
      toast("订阅已删除", true);
    });
    await refresh();
  }));
  $$(".sub-refresh").forEach((button) => button.addEventListener("click", async () => {
    await withBusy("subscription", async () => {
      await api("/api/subscriptions/refresh", { id: Number(button.dataset.id) });
      toast("订阅已刷新", true);
    });
    await refresh();
    await runTest(false);
  }));
}

let toastTimer = null;
function toast(message, ok = false) {
  const node = $("#toast");
  node.textContent = message;
  node.classList.toggle("ok", ok);
  node.classList.add("show");
  if (toastTimer) window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => node.classList.remove("show"), 4200);
}

function formatMs(value) {
  return value === null || value === undefined || !Number.isFinite(Number(value)) ? "--" : Math.round(Number(value)) + " ms";
}

function latencyClass(value) {
  if (value === null || value === undefined) return "none";
  if (value < 100) return "good";
  if (value < 200) return "ok";
  if (value < 350) return "mid";
  return "bad";
}

function barColor(value) {
  const kind = latencyClass(value);
  return kind === "good" ? "#3df0c2" : kind === "ok" ? "#b6e86a" : kind === "mid" ? "#ffb454" : kind === "bad" ? "#ff6464" : "#2a3d43";
}

function formatUptime(ms) {
  if (!ms) return "--";
  const seconds = Math.floor(ms / 1000);
  const hours = Math.floor(seconds / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  if (hours > 0) return hours + "h " + minutes + "m";
  return minutes + "m " + (seconds % 60) + "s";
}

function formatTime(iso) {
  try {
    return new Date(iso).toLocaleTimeString("zh-CN", { hour12: false });
  } catch {
    return "--:--:--";
  }
}

function currentStatus() {
  return state.status;
}

function selectedMode() {
  return state.pendingMode || currentStatus()?.settings?.mode || "tun";
}

function renderChrome() {
  const status = currentStatus();
  if (!status) return;
  const core = status.core;
  const corePill = $("#corePill");
  corePill.classList.toggle("on", core.running);
  corePill.querySelector("span").textContent = core.running ? "内核运行中 · " + core.pid : "内核待机";

  const adminPill = $("#adminPill");
  adminPill.classList.toggle("on", core.admin);
  adminPill.classList.toggle("warn", !core.admin);
  adminPill.querySelector("span").textContent = core.admin ? "管理员权限" : "普通权限 · TUN 不可用";

  // 设置页不再提供连接按钮：加速入口只有游戏页和代理页。

  const subMeta = $("#subMeta");
  if (status.subscription?.count) {
    subMeta.innerHTML = "已导入 <strong>" + status.subscription.count + "</strong> 个节点 · " + escapeHtml(status.subscription.format || "uri") + "<br>" + (status.subscription.importedAt ? formatTime(status.subscription.importedAt) + " 更新" : "");
  } else {
    subMeta.textContent = "未导入订阅";
  }

  renderSubscriptions(status.subscriptions || []);
  const mode = selectedMode();
  $$("#modeSwitch button").forEach((item) => item.classList.toggle("active", item.dataset.mode === mode));
  $("#modeHint").textContent = mode === "tun"
    ? "TUN 接管 Steam 客户端流量（含 UDP），需要管理员权限；首次连接会创建虚拟网卡。"
    : "系统代理只影响读取代理的软件，游戏通常不生效，适合浏览器与下载。";

  const currentNode = status.selected || (status.connected ? "AUTO 自动选择" : "未连接");
  $("#currentNode").textContent = currentNode;
  const node = status.nodes.find((item) => item.name === status.selected);
  const bestNode = status.nodes
    .filter((item) => item.latency && item.latency.avg !== null)
    .sort((a, b) => a.latency.avg - b.latency.avg)[0];
  $("#currentServer").textContent = node ? node.server + ":" + node.port : status.connected ? (bestNode ? "当前最快：" + bestNode.name : "由 url-test 组实时选择最快节点") : "导入订阅后开始";
  const latency = node?.latency?.avg ?? (status.connected ? bestNode?.latency?.avg ?? null : null);
  const latencyNode = $("#currentLatency");
  latencyNode.textContent = formatMs(latency);
  latencyNode.className = latencyClass(latency);
  $("#currentMode").textContent = status.connected ? (status.mode === "tun" ? "TUN" : "系统代理") : status.settings.mode === "tun" ? "TUN (待机)" : "系统代理 (待机)";
  $("#currentPort").textContent = status.settings.mixedPort;

  $("#autoToggle").checked = Boolean(status.settings.autoSelect);
  $("#splitChinaToggle").checked = status.settings.splitChina !== false;
  if (document.activeElement !== $("#autoInterval")) $("#autoInterval").value = status.settings.autoInterval;
  if (document.activeElement !== $("#fullTestInterval")) $("#fullTestInterval").value = status.settings.fullTestInterval || 300;
  if (document.activeElement !== $("#switchMargin")) $("#switchMargin").value = status.settings.switchMargin;
  if (document.activeElement !== $("#testUrl")) $("#testUrl").value = status.settings.testUrl;
  // 订阅链接输入框是「新增订阅」的入口，不是回显栏：2 秒一次的轮询只在用户没动过它时才回填，
  // 否则粘贴进去的链接一失焦就被轮询按旧值覆盖掉（再点「添加订阅」就变成空值）。
  if (!state.subUrlDirty && document.activeElement !== $("#subUrl")) {
    $("#subUrl").value = status.settings.subscriptionUrl || "";
  }
  if (document.activeElement !== $("#mixedPortInput")) $("#mixedPortInput").value = status.settings.mixedPort;

  const coreInfo = $("#coreInfo");
  coreInfo.innerHTML = [
    ["内核版本", core.version ? "mihomo " + core.version : "--"],
    ["控制端口", core.controlPort],
    ["本地端口", core.mixedPort],
    ["运行时长", formatUptime(core.uptime)],
  ].map(([key, value]) => "<div><dt>" + key + "</dt><dd>" + escapeHtml(value) + "</dd></div>").join("");
}

function filteredNodes() {
  const status = currentStatus();
  if (!status) return [];
  const query = state.filter.trim().toLowerCase();
  const nodes = status.nodes.filter((node) => {
    if (!query) return true;
    return (node.name + " " + node.type + " " + node.server).toLowerCase().includes(query);
  });
  return nodes.sort((a, b) => {
    const left = a.latency?.score ?? Number.POSITIVE_INFINITY;
    const right = b.latency?.score ?? Number.POSITIVE_INFINITY;
    return left - right;
  });
}

function renderNodes() {
  const status = currentStatus();
  if (!status) return;
  const nodes = filteredNodes();
  const body = $("#nodeBody");
  const empty = $("#emptyState");
  const hasAny = status.nodes.length > 0;
  // 有节点但搜索没命中时也要给提示：只留一个空表头，用户会以为节点全丢了。
  const noMatch = hasAny && nodes.length === 0;
  empty.classList.toggle("show", nodes.length === 0);
  $("#emptyTitle").textContent = noMatch ? "没有匹配的节点" : "还没有节点";
  $("#emptyText").textContent = noMatch
    ? "换个关键词再搜，清空搜索框可以看全部 " + status.nodes.length + " 个节点。"
    : "在左侧粘贴订阅链接，导入后即可测速并自动选择最快线路。";
  $("#emptyImport").hidden = noMatch;
  body.innerHTML = "";
  const test = status.test || null;
  $("#nodeCount").textContent = status.nodes.length + " 个节点"
    + (nodes.length !== status.nodes.length ? " · 显示 " + nodes.length : "")
    + (test?.running ? " · 测速中 " + (test.tested || 0) + "/" + (test.total || 0) : test?.tested ? " · 可用 " + (test.alive || 0) : "");

  const maxAvg = Math.max(1, ...nodes.map((node) => node.latency?.avg || 0));
  body.innerHTML = nodes.map((node) => {
    const latency = node.latency || null;
    const alive = latency && latency.avg !== null && latency.avg !== undefined;
    const selected = status.selected === node.name;
    const flagMatch = node.name.match(/^([\u{1F1E6}-\u{1F1FF}]{2})\s*/u);
    const flag = flagMatch ? flagMatch[1] : "";
    const displayName = flagMatch ? node.name.slice(flagMatch[0].length) : node.name;
    const width = alive ? Math.max(4, Math.round((latency.avg / maxAvg) * 100)) : 0;
    return '<tr data-name="' + escapeHtml(node.name) + '" class="' + (selected ? "selected " : "") + (alive ? "" : "dead") + '">'
      + '<td class="col-pick"><span class="pick"></span></td>'
      + '<td><div class="node-cell"><span class="flag">' + escapeHtml(flag) + '</span><div><span class="node-name">' + escapeHtml(displayName) + '</span><span class="node-addr">' + escapeHtml(node.server + ":" + node.port) + '</span></div></div></td>'
      + '<td><span class="proto ' + escapeHtml(node.type) + '">' + escapeHtml({ hysteria2: "HY2", shadowsocks: "SS" }[node.type] || node.type) + '</span></td>'
      + '<td class="num"><div class="lat-cell"><span class="metric ' + latencyClass(latency?.avg) + '">' + (alive ? formatMs(latency?.avg) : node.tested ? "不可用" : "--") + '</span><span class="lat-bar"><i style="width:' + width + '%;background:' + barColor(latency?.avg) + '"></i></span></div></td>'
      + '<td class="num metric ' + latencyClass(latency?.jitter) + '">' + (latency?.jitter === null || latency?.jitter === undefined ? "--" : latency.jitter + " ms") + '</td>'
      + '<td class="num metric ' + (latency && latency.loss > 0 ? "bad" : "none") + '">' + (latency ? Math.round((latency.loss || 0) * 100) + "%" : "--") + '</td>'
      + '<td class="num metric none">' + (latency?.score && Number.isFinite(latency.score) ? latency.score : "--") + '</td>'
      + '</tr>';
  }).join("");
}

function renderLogs() {
  const status = currentStatus();
  if (!status) return;
  const logs = (status.logs || []).filter((item) => new Date(item.time).getTime() >= state.logsClearedAt).slice(-100);
  const key = logs.length + ":" + (logs[logs.length - 1]?.time || "") + ":" + (logs[logs.length - 1]?.line || "");
  if (key === state.logsKey) return;
  state.logsKey = key;
  const view = $("#logView");
  const nearBottom = view.scrollHeight - view.scrollTop - view.clientHeight < 40;
  if (!logs.length) {
    view.innerHTML = '<p class="log-empty">暂无日志</p>';
    return;
  }
  view.innerHTML = logs.map((item) => {
    const level = item.level === "error" ? "lv-error" : item.level === "switch" ? "lv-switch" : "lv-info";
    return '<p class="' + level + '"><span class="t">' + formatTime(item.time) + '</span>' + escapeHtml(item.line) + "</p>";
  }).join("");
  if (nearBottom) view.scrollTop = view.scrollHeight;
}

function renderLoading() {
  const status = currentStatus();
  const busy = state.localBusy || status?.busy;
  const loading = $("#loadingState");
  loading.hidden = !busy;
  if (busy) {
    $("#loadingText").textContent = busy === "test" ? "正在通过节点测速…" : busy === "subscription" ? "正在下载订阅…" : busy === "connect" ? "正在启动内核…" : "处理中…";
  }
  $("#testBtn").disabled = Boolean(busy);
  $("#importBtn").disabled = Boolean(busy);
  $("#emptyImport").disabled = Boolean(busy);
}

function apply(status) {
  state.status = status;
  if (status.settings?.mode) state.pendingMode = null;
  renderChrome();
  renderNodes();
  renderLogs();
  renderLoading();
}

async function refresh() {
  const status = await api("/api/status");
  apply(status);
  return status;
}

async function withBusy(label, fn) {
  state.localBusy = label;
  renderLoading();
  try {
    return await fn();
  } catch (error) {
    if (error.code === "ELEVATION_REQUIRED") {
      toast("TUN 模式需要管理员权限：关闭本窗口，右键“以管理员身份运行 start-admin.bat”。");
    } else {
      toast(error.message || String(error));
    }
    throw error;
  } finally {
    state.localBusy = null;
    renderLoading();
    try { await refresh(); } catch {}
  }
}

async function runTest(notify = true) {
  return withBusy("test", async () => {
    const started = Date.now();
    const results = await api("/api/test", {});
    const alive = results.filter((item) => item.avg !== null).length;
    const fastest = results.find((item) => item.avg !== null);
    if (notify) toast("测速完成：" + alive + "/" + results.length + " 可用" + (fastest ? "，最快 " + fastest.avg + "ms" : "") + " · " + Math.round((Date.now() - started) / 1000) + "s", true);
    return results;
  });
}

function bind() {
  // 加速入口只保留游戏页和代理页；设置页不再提供连接按钮。
  $("#importBtn").addEventListener("click", async () => {
    const url = $("#subUrl").value.trim();
    if (!url) return toast("请先填写订阅链接");
    await withBusy("subscription", async () => {
      const sub = await api("/api/subscription", { url });
      // 导入成功后清空输入框，并保持"用户已编辑"状态，免得下一次轮询把链接又填回来。
      state.subUrlDirty = true;
      $("#subUrl").value = "";
      toast("订阅已添加，当前共 " + sub.count + " 个节点", true);
    });
    await refresh();
    await runTest(false);
  });
  $("#subUrl").addEventListener("input", () => { state.subUrlDirty = true; });

  $("#testBtn").addEventListener("click", () => runTest(true));

  $("#emptyImport").addEventListener("click", () => $("#subUrl").focus());

  $("#nodeBody").addEventListener("click", async (event) => {
    const row = event.target.closest("tr[data-name]");
    if (!row) return;
    try {
      await api("/api/select", { node: row.dataset.name });
      await refresh();
      toast("已切换到 " + row.dataset.name, true);
    } catch (error) {
      toast(error.message);
    }
  });

  $$("#modeSwitch button").forEach((button) => {
    button.addEventListener("click", async () => {
      state.pendingMode = button.dataset.mode;
      renderChrome();
      try {
        await api("/api/settings", { mode: button.dataset.mode });
        toast(button.dataset.mode === "tun" ? "已切换到 TUN 模式" : "已切换到系统代理模式", true);
        await refresh();
      } catch (error) {
        toast(error.message);
        state.pendingMode = null;
        await refresh();
      }
    });
  });

  $("#splitChinaToggle").addEventListener("change", async (event) => {
    try {
      await api("/api/settings", { splitChina: event.target.checked });
      toast(event.target.checked ? "国内网站将直连，下载更快" : "所有流量将走节点", true);
      await refresh();
    } catch (error) { toast(error.message); }
  });

  // 开机自启：只有 Electron 壳里才有桥接（xfDesktop），浏览器打开时整块置灰。
  const autostartToggle = $("#autostartToggle");
  const autostartHint = $("#autostartHint");
  async function syncAutostart() {
    if (!autostartToggle) return;
    const bridge = window.xfDesktop;
    if (!bridge?.getAutostart) {
      autostartToggle.disabled = true;
      autostartToggle.checked = false;
      if (autostartHint) autostartHint.textContent = "浏览器里打开时没有系统权限，请在桌面端设置。";
      return;
    }
    try {
      const state = await bridge.getAutostart();
      autostartToggle.disabled = !state.supported;
      autostartToggle.checked = Boolean(state.enabled);
      if (autostartHint && !state.supported) autostartHint.textContent = "当前是开发模式或系统不支持，打包安装后才生效。";
    } catch {
      autostartToggle.disabled = true;
    }
  }
  autostartToggle?.addEventListener("change", async (event) => {
    try {
      const result = await window.xfDesktop.setAutostart(event.target.checked);
      if (result?.error) {
        toast("没写成开机自启：" + result.error);
      } else {
        toast(event.target.checked ? "开机将自动启动（托盘待命）" : "已关闭开机自启", true);
      }
      await syncAutostart();
    } catch (error) {
      toast(error.message || String(error));
      await syncAutostart();
    }
  });
  syncAutostart();

  $("#autoToggle").addEventListener("change", async (event) => {
    try {
      await api("/api/settings", { autoSelect: event.target.checked });
      toast(event.target.checked ? "自动选路已开启" : "自动选路已关闭", true);
      await refresh();
    } catch (error) { toast(error.message); }
  });

  const saveNumber = (selector, key) => {
    $(selector).addEventListener("change", async (event) => {
      try {
        await api("/api/settings", { [key]: Number(event.target.value) });
        await refresh();
      } catch (error) { toast(error.message); }
    });
  };
  saveNumber("#autoInterval", "autoInterval");
  saveNumber("#fullTestInterval", "fullTestInterval");
  saveNumber("#switchMargin", "switchMargin");
  const savePort = async () => {
    const value = Number($("#mixedPortInput").value);
    if (!Number.isInteger(value) || value < 1024 || value > 65535) {
      toast("本地端口必须是 1024–65535 之间的整数");
      return;
    }
    try {
      await api("/api/settings", { mixedPort: value });
      toast("本地端口已改为 " + value, true);
      await refresh();
    } catch (error) {
      toast(error.message);
    }
  };
  $("#savePortBtn").addEventListener("click", savePort);
  $("#mixedPortInput").addEventListener("keydown", (event) => {
    if (event.key === "Enter") savePort();
  });
  $("#testUrl").addEventListener("change", async (event) => {
    try {
      await api("/api/settings", { testUrl: event.target.value.trim() });
      toast("测速目标已更新", true);
      await refresh();
    } catch (error) { toast(error.message); }
  });

  $("#search").addEventListener("input", (event) => {
    state.filter = event.target.value;
    renderNodes();
  });

  $("#clearLog").addEventListener("click", () => {
    state.logsClearedAt = Date.now();
    state.logsKey = "";
    renderLogs();
  });
}

async function boot() {
  bind();
  try {
    await refresh();
  } catch (error) {
    toast("无法连接本地服务：" + error.message);
  }
  const poll = async () => {
    try { await refresh(); } catch {}
    window.setTimeout(poll, 2000);
  };
  window.setTimeout(poll, 2000);
}

boot();
