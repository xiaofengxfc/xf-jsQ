import test from "node:test";
import "./setup.mjs";
import assert from "node:assert/strict";
import { AcceleratorApp, DEFAULT_SETTINGS, normalizeTestUrl } from "../src/app.js";
import { BACKUP_TEST_URLS } from "../src/latency.js";

const PRIMARY = "https://primary.example/generate_204";

/** 只测测速判定逻辑：不碰磁盘、不碰真内核。 */
function makeApp({ latencies = {}, delays = {} } = {}) {
  const app = Object.create(AcceleratorApp.prototype);
  app.settings = { testUrl: PRIMARY, samples: 1, autoSelect: false, pinnedNode: false, mode: "system" };
  app.nodes = ["A", "B"].map((name) => ({ name, type: "vless", server: "1.1.1.1", port: 443 }));
  app.latencies = new Map(Object.entries(latencies).map(([name, avg]) => [name, { name, avg, jitter: 0, loss: 0, score: avg }]));
  app.testedNodes = new Set(Object.keys(latencies));
  app.selected = "A";
  app.connected = true;
  app.busy = null;
  app.testProgress = null;
  app.lastTestAt = null;
  app.events = [];
  app.log = (line) => app.events.push(String(line));
  app.selector = { current: "A", update: () => ({ changed: false }) };
  app.core = {
    running: true,
    startedAt: 1,
    select: async () => {},
    async proxyDelay(name, url) {
      const value = delays[name + "@" + url];
      if (value == null) throw new Error("超时");
      return value;
    },
  };
  return app;
}

test("测速目标全部不可达时不把节点刷成不可用，保留上一轮延迟", async () => {
  const app = makeApp({ latencies: { A: 120, B: 80 } });
  const results = await app.testNodes(null, { silent: true, samples: 1 });
  assert.equal(results.length, 2);
  assert.equal(app.latencies.get("A").avg, 120, "上一轮还能用的节点不能因为一轮全失败就消失");
  assert.equal(app.latencies.get("B").avg, 80);
  assert.equal(app.latencies.get("A").failStreak, undefined, "整轮作废时不累计失败次数，等测速恢复后再说");
  assert.ok(app.events.some((line) => /全部没测通/.test(line)), "要把「测速目标不可达」写进日志");
});

test("主目标不通但备选目标通，节点仍然算可用（这是误判的主要来源）", async () => {
  const app = makeApp({ delays: { ["A@" + BACKUP_TEST_URLS[0]]: 95, ["B@" + BACKUP_TEST_URLS[0]]: 130 } });
  const results = await app.testNodes(null, { silent: true, samples: 1 });
  assert.equal(app.latencies.get("A").avg, 95);
  assert.equal(app.latencies.get("B").avg, 130);
  assert.equal(results.filter((item) => item.avg !== null).length, 2);
});

test("个别节点没测通时先留旧值，连续两轮失败才标不可用", async () => {
  const app = makeApp({ latencies: { A: 120, B: 80 }, delays: { ["B@" + PRIMARY]: 70 } });
  await app.testNodes(null, { silent: true, samples: 1 });
  assert.equal(app.latencies.get("A").avg, 120, "第一轮失败先保留旧值");
  assert.equal(app.latencies.get("A").failStreak, 1);
  assert.equal(app.latencies.get("B").avg, 70);

  await app.testNodes(null, { silent: true, samples: 1 });
  assert.equal(app.latencies.get("A").avg, null, "连续两轮失败才算不可用");
  assert.ok(app.testedNodes.has("A"));
  assert.equal(app.latencies.get("B").avg, 70);
});

test("从没测通过、也补测不通的节点照实标不可用", async () => {
  // B 没有任何可用记录，主目标与备选目标都测不通。
  const app = makeApp({ latencies: { A: 120 }, delays: { ["A@" + PRIMARY]: 60 } });
  await app.testNodes(null, { silent: true, samples: 1 });
  assert.equal(app.latencies.get("B").avg, null);
  assert.ok(app.testedNodes.has("B"));
  assert.equal(app.latencies.get("A").avg, 60);
});

test("测速目标写成缺协议/非 http 的地址时回落到默认目标", () => {
  // 存着这种值会让每一次测速都失败，界面上一百多个节点全变成「不可用」。
  assert.equal(normalizeTestUrl("www.gstatic.com/generate_204"), DEFAULT_SETTINGS.testUrl);
  assert.equal(normalizeTestUrl(""), DEFAULT_SETTINGS.testUrl);
  assert.equal(normalizeTestUrl(null), DEFAULT_SETTINGS.testUrl);
  assert.equal(normalizeTestUrl("ftp://example.com/204"), DEFAULT_SETTINGS.testUrl);
  assert.equal(normalizeTestUrl("https://example.com/generate_204"), "https://example.com/generate_204");
});
