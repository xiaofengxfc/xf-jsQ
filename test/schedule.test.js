import test from "node:test";
import assert from "node:assert/strict";
import { AcceleratorApp, shouldRunFullTest, upgradeSettings } from "../src/app.js";

const MINUTE = 60 * 1000;

test("全量测速按 fullTestInterval 降频，不会每个间隔都全量扫全部节点", () => {
  const base = { now: 10 * MINUTE, lastFullAt: 0, fullIntervalMs: 5 * MINUTE, gameRunning: false };
  assert.equal(shouldRunFullTest(base), true, "超过间隔要做一次全量");
  assert.equal(shouldRunFullTest({ ...base, lastFullAt: 9 * MINUTE }), false, "刚测过就不该再全量");
  assert.equal(shouldRunFullTest({ ...base, now: 15 * MINUTE }), true);
});

test("游戏正在进行时不做全量测速", () => {
  assert.equal(shouldRunFullTest({ now: 60 * MINUTE, lastFullAt: 0, fullIntervalMs: 5 * MINUTE, gameRunning: true }), false);
});

test("全量间隔有下限，防止设置过小把节点测爆", () => {
  assert.equal(shouldRunFullTest({ now: 30 * 1000, lastFullAt: 0, fullIntervalMs: 1000, gameRunning: false }), false);
  assert.equal(shouldRunFullTest({ now: 61 * 1000, lastFullAt: 0, fullIntervalMs: 1000, gameRunning: false }), true);
});

test("刚连上的一分钟内不排全量测速（用户这会儿正在开游戏/开网页）", () => {
  const connectAt = 100 * MINUTE;
  const due = shouldRunFullTest({
    now: connectAt + 20 * 1000,
    lastFullAt: 0,
    fullIntervalMs: 5 * MINUTE,
    gameRunning: false,
    notBefore: connectAt + 90 * 1000,
  });
  assert.equal(due, false);
  // 静默期过了，该扫还是要扫，不能因为加了静默期就再也不测。
  assert.equal(shouldRunFullTest({
    now: connectAt + 2 * MINUTE,
    lastFullAt: 0,
    fullIntervalMs: 5 * MINUTE,
    gameRunning: false,
    notBefore: connectAt + 90 * 1000,
  }), true);
});

test("TUN MTU 跟随 mihomo 的默认 9000，老配置里的 1500 会被升级", () => {
  assert.equal(upgradeSettings({ tunMtu: 1500 }).tunMtu, 9000);
  assert.equal(upgradeSettings({ tunMtu: 9000 }).tunMtu, 9000);
  assert.equal(upgradeSettings({ tunMtu: 1400 }).tunMtu, 1400, "用户自己改过的值不要动");
  assert.equal(upgradeSettings({}).tunMtu, undefined);
});

/** 只测调度判定：不碰磁盘与网络。 */
function schedulingApp(overrides = {}) {
  const app = {
    connected: true,
    autoRunning: false,
    busy: null,
    warming: false,
    settings: { fullTestInterval: 300, autoSelect: true, pinnedNode: false },
    lastFullTestAt: 0,
    fullTestNotBefore: 0,
    fullRuns: 0,
    probes: 0,
    acceleratedGameRunning: () => false,
    networkBusy: async () => false,
    testNodes: async () => { app.fullRuns += 1; return []; },
    probeCurrentNode: async () => { app.probes += 1; },
    log: () => {},
  };
  return Object.assign(app, overrides);
}

test("代理上正跑着流量时跳过后台全量测速", async () => {
  const app = schedulingApp({ networkBusy: async () => true });
  await AcceleratorApp.prototype.autoRound.call(app);
  assert.equal(app.fullRuns, 0, "有流量在跑时不该再开十几个并发连接去测所有节点");
  assert.equal(app.probes, 0, "跳过这一轮就等下一轮，不要再叠一层探测");
});

test("没流量且到了间隔才做全量测速", async () => {
  const app = schedulingApp();
  await AcceleratorApp.prototype.autoRound.call(app);
  assert.equal(app.fullRuns, 1);
  assert.equal(app.probes, 0);
});

test("静默期内只探当前线路，不做全量", async () => {
  const app = schedulingApp({ fullTestNotBefore: Date.now() + 60000 });
  await AcceleratorApp.prototype.autoRound.call(app);
  assert.equal(app.fullRuns, 0);
  assert.equal(app.probes, 1);
});
