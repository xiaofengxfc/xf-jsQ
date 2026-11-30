import test from "node:test";
import assert from "node:assert/strict";
import {
  escapeHtml, formatLatency, latencyTone, categoriesOf, filterGames, selectGame,
  accelerateScope, acceleratingGameId, isAccelerating, nodeSignature, bestNode,
  railItemHtml, gridItemHtml,
} from "../shared/game-library.js";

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

test("categoriesOf 去重且首项是全部", () => {
  assert.deepEqual(categoriesOf(GAMES), ["全部", "FPS", "MOBA", "动作"]);
  assert.deepEqual(categoriesOf(GAMES, { installedOnly: true }), ["全部", "FPS", "MOBA"]);
});

test("filterGames 默认只出已安装，支持分类与关键词", () => {
  assert.deepEqual(filterGames(GAMES).map((g) => g.id), ["cs2", "lol"]);
  assert.deepEqual(filterGames(GAMES, { category: "MOBA" }).map((g) => g.id), ["lol"]);
  assert.deepEqual(filterGames(GAMES, { query: "cs" }).map((g) => g.id), ["cs2"]);
  assert.deepEqual(filterGames(GAMES, { query: "英雄" }).map((g) => g.id), ["lol"]);
  assert.deepEqual(filterGames(GAMES, { query: "动作", installedOnly: false }).map((g) => g.id), ["zzz"]);
  assert.deepEqual(filterGames(GAMES, { installedOnly: false }).map((g) => g.id), ["cs2", "lol", "zzz"]);
});

test("selectGame 记住的选择失效时回退", () => {
  assert.equal(selectGame(GAMES, "lol"), "lol");
  assert.equal(selectGame(GAMES, "zzz"), "cs2", "未安装的选择应回退到第一个已安装游戏");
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
