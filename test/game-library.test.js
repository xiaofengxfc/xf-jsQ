import test from "node:test";
import assert from "node:assert/strict";
import {
  escapeHtml, formatLatency, latencyTone, categoriesOf, filterGames, selectGame, libraryCounts,
  ALL_CATEGORIES, INSTALLED_CATEGORY,
  accelerateScope, acceleratingGameId, isAccelerating, nodeSignature, bestNode,
  railItemHtml, gridItemHtml, rowItemHtml, pickRowHtml, pickListHtml, isAutoMode, exitNodeName,
  needsAccelerateBeforeLaunch,
  formatDuration, formatLoss, sparklinePoints, networkLabel, networkText, accelUptime,
} from "../shared/game-library.js";

const NODES = [
  { name: "SG-03", type: "trojan", server: "sg", latency: { avg: 135 } },
  { name: "HK-01", type: "vless", server: "hk", latency: { avg: 68 } },
  { name: "JP-02", type: "hysteria2", server: "jp", latency: { avg: null } },
];

const GAMES = [
  { id: "cs2", name: "CS2", short: "CS2", category: "FPS", installed: true, icon: "/a.png" },
  { id: "lol", name: "英雄联盟", short: "LOL", category: "MOBA", installed: true },
  { id: "zzz", name: "绝区零", short: "绝", category: "动作", installed: false },
];

test("escapeHtml 转义标签与引号", () => {
  assert.equal(escapeHtml(`<b title="x">'&</b>`), "&lt;b title=&quot;x&quot;&gt;&#39;&amp;&lt;/b&gt;");
  assert.equal(escapeHtml(null), "");
});

test("formatLatency / latencyTone", () => {
  assert.equal(formatLatency(68), "68 ms");
  assert.equal(formatLatency(68.6), "69 ms");
  assert.equal(formatLatency(null), "--");
  assert.equal(formatLatency(undefined), "--");
  assert.equal(latencyTone(50), "good");
  assert.equal(latencyTone(150), "mid");
  assert.equal(latencyTone(260), "bad");
  assert.equal(latencyTone(null), "none");
});

test("categoriesOf：全部/已安装在前，分类按数量排序", () => {
  const list = [
    { id: "a", category: "FPS", installed: true },
    { id: "b", category: "FPS", installed: true },
    { id: "c", category: "MOBA", installed: false },
    { id: "d", category: "动作", installed: false },
  ];
  const all = categoriesOf(list);
  assert.equal(all[0], ALL_CATEGORIES);
  assert.equal(all[1], INSTALLED_CATEGORY, "全部之后是「已安装」伪分类");
  assert.equal(all[2], "FPS", "数量最多的分类排前面");
  assert.ok(all.includes("MOBA") && all.includes("动作"));
  assert.deepEqual(categoriesOf(list, { installedOnly: true }), [ALL_CATEGORIES, "FPS"]);
});

test("filterGames 支持「已安装」伪分类与别名搜索", () => {
  const list = [
    { id: "cs2", name: "CS2", category: "FPS", installed: true, aliases: ["反恐精英"] },
    { id: "zzz", name: "绝区零", category: "动作", installed: false },
  ];
  assert.deepEqual(filterGames(list, { category: INSTALLED_CATEGORY, installedOnly: false }).map((g) => g.id), ["cs2"]);
  assert.deepEqual(filterGames(list, { query: "反恐", installedOnly: false }).map((g) => g.id), ["cs2"], "别名也能搜到");
});

test("libraryCounts 统计已安装与总数", () => {
  assert.deepEqual(libraryCounts(GAMES), { installed: 2, total: 3 });
  assert.deepEqual(libraryCounts([]), { installed: 0, total: 0 });
});

test("filterGames 默认只出已安装，支持分类与关键词", () => {
  assert.deepEqual(filterGames(GAMES).map((g) => g.id), ["cs2", "lol"]);
  assert.deepEqual(filterGames(GAMES, { category: "MOBA" }).map((g) => g.id), ["lol"]);
  assert.deepEqual(filterGames(GAMES, { query: "cs" }).map((g) => g.id), ["cs2"]);
  assert.deepEqual(filterGames(GAMES, { query: "英雄" }).map((g) => g.id), ["lol"]);
  assert.deepEqual(filterGames(GAMES, { query: "动作", installedOnly: false }).map((g) => g.id), ["zzz"]);
  assert.deepEqual(filterGames(GAMES, { installedOnly: false }).map((g) => g.id), ["cs2", "lol", "zzz"]);
});

test("selectGame：只记住已安装的游戏，未安装的会回退", () => {
  assert.equal(selectGame(GAMES, "lol"), "lol");
  assert.equal(selectGame(GAMES, "zzz"), "cs2", "列表只展示已安装的游戏，未安装的选择应回退");
  assert.equal(selectGame(GAMES, "gone"), "cs2", "失效的选择回退到第一个已安装游戏");
  assert.equal(selectGame(GAMES, ""), "cs2");
  assert.equal(selectGame([], "x"), "");
});

test("accelerateScope 兼容两端状态字段", () => {
  assert.equal(accelerateScope({ connected: false }), "idle");
  assert.equal(accelerateScope({ connected: true, globalProxy: true, activeGame: { id: "cs2" } }), "global");
  assert.equal(accelerateScope({ connected: true, activeGame: { id: "cs2" } }), "game");
  assert.equal(accelerateScope({ connected: true, scope: "game", settings: { gamePackages: ["zzz"] } }), "game");
  assert.equal(accelerateScope({ connected: true, scope: "global", settings: { gamePackages: ["zzz"] } }), "global");
});

test("F3 回归：全局代理时不把任何游戏当成加速中", () => {
  const globalAndroid = { connected: true, scope: "global", settings: { gamePackages: ["zzz"] } };
  assert.equal(acceleratingGameId(globalAndroid), null);
  assert.equal(isAccelerating(globalAndroid, "zzz"), false);
  const globalDesktop = { connected: true, globalProxy: true, activeGame: { id: "cs2" } };
  assert.equal(acceleratingGameId(globalDesktop), null);
  assert.equal(isAccelerating(globalDesktop, "cs2"), false);
});

test("按游戏加速时只认那一个游戏", () => {
  const game = { connected: true, scope: "game", settings: { gamePackages: ["zzz"] } };
  assert.equal(acceleratingGameId(game), "zzz");
  assert.equal(isAccelerating(game, "zzz"), true);
  assert.equal(isAccelerating(game, "cs2"), false);
  const desktop = { connected: true, activeGame: { id: "lol" } };
  assert.equal(isAccelerating(desktop, "lol"), true);
  assert.equal(isAccelerating(desktop, "cs2"), false);
});

test("G1 回归：开始游戏时未加速要先建连，已加速只启动游戏", () => {
  assert.equal(needsAccelerateBeforeLaunch(null), true, "状态未知时按需要衔接处理");
  assert.equal(needsAccelerateBeforeLaunch({ connected: false }), true, "未加速时点开始游戏要先建连");
  assert.equal(needsAccelerateBeforeLaunch({ connected: false, subscription: { count: 12 } }), true);
  // 已经加速时不论游戏分流还是全局代理，都只启动游戏，不改变当前加速范围。
  assert.equal(needsAccelerateBeforeLaunch({ connected: true, scope: "game", activeGame: { id: "cs2" } }), false);
  assert.equal(needsAccelerateBeforeLaunch({ connected: true, scope: "global", globalProxy: true }), false);
});

test("nodeSignature 区分不同节点列表", () => {
  assert.notEqual(nodeSignature([{ name: "a" }, { name: "b" }]), nodeSignature([{ name: "ab" }]));
});

test("bestNode 取最低延迟，忽略未测速节点", () => {
  const best = bestNode([{ name: "a", latency: { avg: 120 } }, { name: "b", latency: { avg: null } }, { name: "c", latency: { avg: 40 } }]);
  assert.equal(best.name, "c");
  assert.equal(bestNode([]), null);
});

test("卡片刻画带上选中态、加速态并转义名称", () => {
  const game = { id: "x", name: "<script>", icon: "/i.png" };
  const rail = railItemHtml(game, { selected: true, accelerating: true });
  assert.match(rail, /rail-item selected accelerating/);
  assert.match(rail, /&lt;script&gt;/);
  assert.ok(!rail.includes("<script>"), "名称必须转义");
  const tile = gridItemHtml(game, { selected: false, accelerating: true });
  assert.match(tile, /game-tile accelerating/);
  assert.match(tile, /加速中/);
  assert.match(tile, /data-game="x"/);
});

test("加速时长与丢包率格式化", () => {
  assert.equal(formatDuration(0), "00:00:00");
  assert.equal(formatDuration(23000), "00:00:23");
  assert.equal(formatDuration(3661000), "01:01:01");
  assert.equal(formatDuration(null), "00:00:00");
  assert.equal(formatLoss(0), "0%");
  assert.equal(formatLoss(0.026), "3%");
  assert.equal(formatLoss(null), "--");
});

test("走势采样点始终落在画布内", () => {
  assert.equal(sparklinePoints([42]), "", "少于两个采样点不画");
  const points = sparklinePoints([10, 20, 30], { width: 100, height: 32 }).split(" ");
  assert.equal(points.length, 3);
  assert.equal(points[0], "0,23.1", "最低值按比例落点，不贴底");
  const ys = points.map((point) => Number(point.split(",")[1]));
  assert.ok(ys[0] > ys[1] && ys[1] > ys[2], "延迟越高画得越高");
  for (const point of points) {
    const [x, y] = point.split(",").map(Number);
    assert.ok(x >= 0 && x <= 100, "x 越界: " + point);
    assert.ok(y >= 0 && y <= 32, "y 越界: " + point);
  }
  assert.match(sparklinePoints([1, 2, 3], { ceiling: 100 }), /^0,31\.7 50,31\.4 100,31/);
});

test("网络类型文案：只认真实类型，不把 effectiveType 当类型", () => {
  assert.equal(networkLabel({ type: "wifi" }), "Wi-Fi");
  assert.equal(networkLabel({ type: "cellular" }), "移动网络");
  assert.equal(networkLabel({ type: "cellular", subtype: "5g" }), "移动网络 · 5G");
  assert.equal(networkLabel({ type: "ethernet" }), "有线网络");
  assert.equal(networkLabel({ type: "none" }), "离线");
  assert.equal(networkLabel(null), "");
  // 回归：桌面端 navigator.connection 只有 effectiveType，以前被标成「4G」。
  assert.equal(networkLabel({ effectiveType: "4g" }), "");
  assert.equal(networkLabel({ type: undefined, effectiveType: "3g" }), "");
});

test("networkText：后端类型优先，浏览器兜底，都没有是未知网络", () => {
  assert.equal(networkText({ network: { type: "ethernet" } }, { type: "wifi" }), "有线网络");
  assert.equal(networkText({}, { type: "wifi" }), "Wi-Fi");
  assert.equal(networkText({ network: { type: "wifi" } }, undefined), "Wi-Fi");
  assert.equal(networkText({}, { effectiveType: "4g" }), "未知网络");
  assert.equal(networkText(null, null), "未知网络");
});

test("已加速时长按连接时刻算，断开归零、重连重新计时", () => {
  const now = 1_700_000_000_000;
  assert.equal(accelUptime({ connected: true, connectedSince: now - 23000 }, now), 23000);
  assert.equal(accelUptime({ connected: true, connectedSince: now + 5000 }, now), 0, "时钟回拨不能出现负数");
  assert.equal(accelUptime({ connected: false, connectedSince: now - 23000 }, now), 0, "断开后归零");
  assert.equal(accelUptime({ connected: true }, now), 0);
  assert.equal(accelUptime(null, now), 0);
});

test("未安装与无封面：置灰、标注未安装、用首字母色块", () => {
  const rail = railItemHtml({ id: "x", name: "某游戏", short: "某", tone: "#123456", installed: false });
  assert.match(rail, /rail-item uninstalled/);
  assert.match(rail, /rail-icon letter/);
  assert.match(rail, /--tone:#123456/);
  assert.match(rail, /未安装/);
  const row = rowItemHtml({ id: "x", name: "某游戏", category: "动作", installed: false });
  assert.match(row, /game-row uninstalled/);
  assert.match(row, /未安装/);
  assert.ok(!row.includes("--art"), "没有封面就不铺底图");
  const tile = gridItemHtml({ id: "x", name: "某游戏", short: "某", installed: false });
  assert.match(tile, /tile-badge off/);
});

test("手机端大卡片带底图、选中态与加速胶囊", () => {
  const html = rowItemHtml({ id: "cs2", name: "CS2", category: "FPS", icon: "/i.png" }, { selected: true, accelerating: true });
  assert.match(html, /class="game-row selected accelerating"/);
  assert.match(html, /style="--art:url\('\/i\.png'\)"/);
  assert.match(html, /打开游戏/);
  assert.match(html, /FPS/);
});

test("节点行：自动项与节点项、延迟与选中态", () => {
  const auto = pickRowHtml(null, { active: true, auto: true });
  assert.match(auto, /class="pick-row active"/);
  assert.match(auto, /data-node=""/);
  assert.match(auto, /自动选择/);
  assert.ok(!auto.includes("pick-lat"), "自动项不显示延迟");
  const node = pickRowHtml({ name: "HK-01", type: "vless", server: "hk.example.com", latency: { avg: 68 } }, { active: false });
  assert.match(node, /data-node="HK-01"/);
  assert.match(node, /VLESS · hk\.example\.com/);
  assert.match(node, /68 ms/);
  assert.match(node, /pick-lat good/);
  const noLatency = pickRowHtml({ name: "JP", type: "trojan", server: "jp" });
  assert.match(noLatency, /--/);
});

test("isAutoMode 认自动开关，手动锁定的节点不算自动", () => {
  assert.equal(isAutoMode({ settings: { autoSelect: true } }), true);
  assert.equal(isAutoMode({ settings: { autoSelect: true, pinned: false } }), true);
  assert.equal(isAutoMode({ settings: { autoSelect: true, pinned: true } }), false);
  assert.equal(isAutoMode({ settings: { autoSelect: false } }), false);
  assert.equal(isAutoMode(null), false);
});

test("G4 回归：自动选择模式下出口节点显示实际线路名", () => {
  // 后端没把自动选中的节点写进 selected 时，用实测最低延迟兜底，不能再显示「自动选择」。
  const autoNoSelected = { connected: true, selected: null, nodes: NODES, settings: { autoSelect: true } };
  assert.equal(exitNodeName(autoNoSelected), "HK-01");
  // 后端写了 selected 就用它（自动选中的那条线）。
  const autoSelected = { connected: true, selected: "SG-03", nodes: NODES, settings: { autoSelect: true } };
  assert.equal(exitNodeName(autoSelected), "SG-03");
  // 一个节点都没有时才是「自动选择」。
  assert.equal(exitNodeName({ nodes: [], selected: null }), "自动选择");
  assert.equal(exitNodeName(null), "自动选择");
  // selected 指向已不在列表里的旧节点名，仍然显示这个名字，不回退成占位文案。
  assert.equal(exitNodeName({ selected: "旧节点", nodes: NODES }), "旧节点");
});

test("pickListHtml 自动行在最前、节点按延迟升序、选中态只出现一处", () => {
  const auto = pickListHtml({ nodes: NODES, selected: null, settings: { autoSelect: true } });
  const firstRow = auto.slice(0, auto.indexOf("</button>"));
  assert.match(firstRow, /data-node=""/);
  assert.match(firstRow, /pick-row active/, "自动模式下自动行是选中态");
  assert.match(firstRow, /当前线路 HK-01/);
  assert.equal((auto.match(/pick-row active/g) || []).length, 1, "只能有一行是选中态");
  const order = [...auto.matchAll(/data-node="([^"]*)"/g)].map((m) => m[1]);
  assert.deepEqual(order, ["", "HK-01", "SG-03", "JP-02"], "自动行在前，其余按延迟升序，未测速排最后");

  const pinned = pickListHtml({ nodes: NODES, selected: "SG-03", settings: { autoSelect: true, pinned: true } });
  const activeRows = [...pinned.matchAll(/class="pick-row active" data-node="([^"]*)"/g)].map((m) => m[1]);
  assert.deepEqual(activeRows, ["SG-03"], "锁定节点后只有该节点是选中态");
  assert.ok(!pinned.includes("当前线路"), "锁定后自动行不再显示当前线路");
});