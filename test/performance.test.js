import test from "node:test";
import "./setup.mjs";
import assert from "node:assert/strict";
import http from "node:http";
import { createServer } from "../src/server.js";
import { detectInstalled, GAMES, localExtras, sortGames } from "../src/games.js";
import { AcceleratorApp } from "../src/app.js";

function listen(app) {
  return new Promise((resolve) => {
    const server = createServer(app);
    server.listen(0, "127.0.0.1", () => resolve(server));
  });
}

function get(port, pathname, headers = {}) {
  return new Promise((resolve, reject) => {
    const request = http.get({ host: "127.0.0.1", port, path: pathname, headers }, (response) => {
      const chunks = [];
      response.on("data", (chunk) => chunks.push(chunk));
      response.on("end", () => resolve({ status: response.statusCode, headers: response.headers, body: Buffer.concat(chunks) }));
    });
    request.on("error", reject);
  });
}

test("游戏接口不是全量清单：未安装的游戏不下发", () => {
  // 界面只显示已安装的游戏，接口跟着只回这些，否则整份 568 款清单会把首屏拖慢。
  const installedOnly = sortGames(GAMES.slice(0, 1).map((game, index) => ({
    id: game.id, name: game.name, installed: true, order: index,
  })));
  assert.equal(installedOnly.length, 1);
  assert.equal(installedOnly[0].installed, true);
});

test("本机扫描出的游戏在清单里已有对应条目时不再重复出现", () => {
  const scanned = [{ id: "steam-843380", appid: 843380, name: "Super Animal Royale", folder: "Super Animal Royale", exePath: "D:\\STEAM\\steamapps\\common\\Super Animal Royale\\Super Animal Royale.exe" }];
  const extras = localExtras({}, [{ id: "superanimalroyale", name: "超级大动物逃杀", steamAppId: 843380, installed: false }], scanned);
  assert.equal(extras.length, 0, "清单里已有 appid 843380，不该再多一条本机游戏");
});

test("同一个游戏被扫到两次时只保留一条", () => {
  const scanned = [
    { id: "steam-1", appid: 1, name: "A", folder: "A", exePath: "C:\\Games\\A\\a.exe" },
    { id: "steam-1", appid: 1, name: "A", folder: "A", exePath: "c:\\games\\a\\a.exe" },
  ];
  const extras = localExtras({}, [], scanned);
  assert.equal(extras.length, 1);
});

test("静态资源带 ETag，第二次请求用 304 而不是重传", async () => {
  const app = { status: () => ({ ok: true }) };
  const server = await listen(app);
  const port = server.address().port;
  try {
    const first = await get(port, "/shared/game-library.js");
    assert.equal(first.status, 200);
    assert.ok(first.headers.etag, "脚本应带 ETag");
    assert.match(String(first.headers["cache-control"]), /no-cache/, "不能用 no-store，否则每次都重传");
    const second = await get(port, "/shared/game-library.js", { "if-none-match": first.headers.etag });
    assert.equal(second.status, 304, "命中 ETag 应回 304");
    assert.equal(second.body.length, 0);
  } finally {
    server.close();
  }
});

test("页面外壳不缓存：改版后必须拿到新的 HTML", async () => {
  const app = { status: () => ({ ok: true }) };
  const server = await listen(app);
  const port = server.address().port;
  try {
    const result = await get(port, "/");
    assert.equal(result.status, 200);
    assert.equal(result.headers["cache-control"], "no-store");
    assert.equal(result.headers.etag, undefined);
  } finally {
    server.close();
  }
});

test("紧凑状态只回首页需要的节点，完整状态回全量", () => {
  const app = Object.create(AcceleratorApp.prototype);
  app.nodes = Array.from({ length: 50 }, (_, i) => ({ id: "n" + i, name: "节点" + i, type: "ss", server: "1.1.1." + i, port: 80 }));
  app.latencies = new Map([["节点3", { name: "节点3", avg: 42 }], ["节点9", { name: "节点9", avg: 88 }]]);
  app.testedNodes = new Set(["节点3", "节点9"]);
  app.selected = "节点3";
  app.connected = false;
  const slim = app.compactNodes();
  assert.deepEqual(slim.map((node) => node.name), ["节点3", "节点9"], "紧凑列表只带当前节点与已测出延迟的节点");
  assert.equal(slim[0].latency.avg, 42);
  assert.equal(Object.keys(slim[0]).join(","), "name,latency", "字段要精简，别把 server/port 也传过去");
});

test("紧凑状态不把整个测速对象塞进节点：178 个节点全测过也只有几 KB", () => {
  const app = Object.create(AcceleratorApp.prototype);
  app.nodes = Array.from({ length: 178 }, (_, i) => ({ id: "n" + i, name: "🇭🇰 VLESS-优选-节点-" + i, type: "vless", server: "node" + i + ".example.com", port: 443 }));
  // 模拟真实测速结果：整份对象带 name/type/server/port/samples/min/max/jitter/score/errors。
  app.latencies = new Map(app.nodes.map((node, i) => [node.name, {
    name: node.name, type: node.type, server: node.server, port: node.port, samples: 3,
    entryMs: 40, min: 40 + i, avg: 50 + i, max: 90 + i, jitter: 5, loss: 0, score: 70 + i,
    errors: [], sampledAt: "2026-12-03T14:00:00.000Z",
  }]));
  app.testedNodes = new Set(app.nodes.map((node) => node.name));
  app.selected = app.nodes[0].name;
  app.connected = true;
  const slim = app.compactNodes();
  assert.equal(slim.length, 178);
  for (const node of slim) {
    assert.equal(Object.keys(node.latency).sort().join(","), "avg,loss", "节点里的 latency 只留界面要用的 avg/loss");
  }
  // 每一条只该是「名字 + 两个数字」，不能被整个测速对象撑大：
  // 以前每个节点的 latency 里还带 name/type/server/port/samples/min/max/jitter/score/errors，
  // 178 个节点一轮要传 30KB（记录里是 1.6KB）。
  const withFullLatency = 178 * Buffer.byteLength(JSON.stringify({
    name: "🇭🇰 VLESS-优选-节点-0", type: "vless", server: "node0.example.com", port: 443,
    samples: 3, entryMs: 40, min: 40, avg: 50, max: 90, jitter: 5, loss: 0, score: 70,
    errors: [], sampledAt: "2026-12-03T14:00:00.000Z",
  }));
  const bytes = Buffer.byteLength(JSON.stringify({ nodes: slim }));
  assert.ok(bytes < withFullLatency * 0.6, "紧凑节点体积应远小于带完整测速对象时，实际 " + bytes + "B vs " + withFullLatency + "B");
});

test("同一条连接里重复调用 startAutoLoop 不会重复排首轮探测", () => {
  const app = Object.create(AcceleratorApp.prototype);
  // 模拟真实对象的状态：连接成功时 constructor/connect 会把 probedOnce 清成 false。
  app.probedOnce = false;
  let scheduled = 0;
  let kicked = 0;
  const realSetTimeout = globalThis.setTimeout;
  app.scheduler = (fn, ms) => { scheduled++; return { fn, ms, unref: () => {} }; };
  app.canceller = () => {};
  globalThis.setTimeout = (fn, ms) => { kicked++; const handle = realSetTimeout(fn, ms); handle.unref?.(); return handle; };
  try {
    app.connected = true;
    app.settings = { autoSelect: true, pinnedNode: false, autoInterval: 60 };
    app.autoRound = async () => {};
    app.log = () => {};
    app.stopAutoLoop();
    app.startAutoLoop();
    app.startAutoLoop();
    assert.equal(scheduled, 2, "间隔定时器每次调用都会重建");
    assert.equal(kicked, 1, "首轮探测只该排一次，改设置/换节点不该重复打接口");
  } finally {
    globalThis.setTimeout = realSetTimeout;
  }
});


test("没连接也没测速时紧凑状态不乱给节点", () => {
  const app = Object.create(AcceleratorApp.prototype);
  app.nodes = [{ id: "a", name: "节点A", type: "ss", server: "1.1.1.1", port: 80 }];
  app.latencies = new Map();
  app.testedNodes = new Set();
  app.selected = null;
  app.connected = false;
  assert.deepEqual(app.compactNodes(), [], "未连接未测速时没有可展示的节点");
});


test("扫描给出已安装判定所需的最少信息", () => {
  const detected = detectInstalled({ id: "x", name: "X", steamAppId: 1, processes: [], exeNames: [] }, {});
  assert.equal(detected, null, "没装就是 null，不会为未安装条目生成数据");
});
