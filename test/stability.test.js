import test from "node:test";
import assert from "node:assert/strict";
import { AcceleratorApp } from "../src/app.js";
import { networkFingerprint } from "../src/network.js";

/** 不碰磁盘/网络的轻量实例：只测连接自愈的判定逻辑。 */
function makeApp() {
  const app = Object.create(AcceleratorApp.prototype);
  app.settings = { testUrl: "https://x", mode: "tun", selectedNode: "", pinnedNode: false, autoSelect: true };
  app.nodes = [{ name: "A" }, { name: "B" }];
  app.selected = "A";
  app.latencies = new Map([["A", { avg: 120 }], ["B", { avg: 80 }]]);
  app.testedNodes = new Set(["A", "B"]);
  app.connected = true;
  app.recovering = false;
  app.healthFailures = 0;
  app.nodeFailures = 0;
  app.recoverCount = 0;
  app.lastRecoverAt = 0;
  app.coreRestarts = [];
  app.deadNodes = new Map();
  app.logs = [];
  app.busy = null;
  app.warming = false;
  app.gameRunningCache = null;
  app.events = [];
  app.log = (line) => app.events.push(String(line));
  app.selector = { current: "A", reset() {} };
  app.stopAutoLoop = () => {};
  app.stopHealthLoop = () => {};
  return app;
}

test("放弃自动恢复时要把系统代理还原，别留个没人监听的端口给系统", async () => {
  const app = makeApp();
  let released = 0;
  app.releaseSystemProxy = () => { released += 1; };
  app.settleUsage = () => {};
  app.recoverCount = 5;
  app.lastRecoverAt = Date.now();
  app.settings.mode = "system";
  // 恢复次数已经超限：这一轮直接放弃，不改动网络却留下系统代理
  await app.recover("线路失效");
  assert.equal(released, 1, "放弃恢复必须还原系统代理");
  assert.equal(app.connected, false);
  assert.match(String(app.lastError), /请手动重连/);
});

test("改设置重建内核前先结算时长，这一段不能丢", async () => {
  const app = makeApp();
  let settled = 0;
  let connectedWith = null;
  app.settleUsage = () => { settled += 1; };
  app.writeJson = () => {};
  app.log = () => {};
  app.selector = { margin: 20, reset() {} };
  app.startAutoLoop = () => {};
  app.status = () => ({ ok: true });
  app.connectedAt = 12345;
  app.connect = async (options) => { connectedWith = options; return {}; };
  // 只改一个需要重建内核的字段
  await app.updateSettings({ mixedPort: 7891 });
  assert.equal(settled, 1, "重建内核前必须把当前这一段结算掉，否则永久记账丢失");
  assert.ok(connectedWith, "配置变更要触发一次重连");
  app.settings.autoSelect = true;
});

test("内核反复退出到上限后同样还原系统代理", () => {
  const app = makeApp();
  let released = 0;
  app.releaseSystemProxy = () => { released += 1; };
  app.settleUsage = () => {};
  app.coreRestarts = [Date.now() - 1000, Date.now() - 2000, Date.now() - 3000, Date.now() - 4000, Date.now() - 5000];
  app.handleCoreExit({ code: 1 });
  assert.equal(released, 1, "停止自动重启时不能把系统代理留在死端口上");
  assert.equal(app.connected, false);
});

test("连续失败不到 3 次不触发恢复，达到 3 次才重建连接", async () => {
  const app = makeApp();
  let recoveries = 0;
  app.recover = async () => { recoveries += 1; };
  await app.registerHealthFailure("第一次");
  await app.registerHealthFailure("第二次");
  assert.equal(recoveries, 0);
  await app.registerHealthFailure("第三次");
  assert.equal(recoveries, 1);
  // 计数清零，恢复后从 0 重新累计
  assert.equal(app.healthFailures, 0);
});

test("当前线路不可用时切到实测最低延迟的另一条线路", async () => {
  const app = makeApp();
  const selected = [];
  app.core = { select: async (group, name) => selected.push([group, name]) };
  app.writeJson = () => {};
  app.settings = { ...app.settings };
  const ok = await app.switchToHealthyNode();
  assert.equal(ok, true);
  assert.deepEqual(selected, [["GAME", "B"]]);
  assert.equal(app.selected, "B");
});

test("没有任何其他可用线路时不乱切，交回上层走整体重建", async () => {
  const app = makeApp();
  app.latencies = new Map([["A", { avg: 120 }]]);
  assert.equal(await app.switchToHealthyNode(), false);
  assert.equal(app.selected, "A");
});

test("自动恢复次数超过上限后停止重试，标记错误而不是无限重连", async () => {
  const app = makeApp();
  app.recoverCount = 5;
  app.lastRecoverAt = Date.now();
  let connects = 0;
  app.connect = async () => { connects += 1; };
  await app.recover("心跳失败");
  assert.equal(connects, 0);
  assert.match(String(app.lastError), /请手动重连/);
  assert.equal(app.connected, false);
});

test("内核意外退出会排一次恢复，十分钟内的重启次数用于限流", () => {
  const app = makeApp();
  const recoveries = [];
  app.recover = async (reason) => recoveries.push(reason);
  app.handleCoreExit({ code: 1 });
  assert.equal(app.coreRestarts.length, 1);
  // 恢复是延后触发的，这里直接验证计数与日志意图
  assert.ok(app.events.some((line) => line.includes("正在自动重启")));

  app.coreRestarts = [Date.now(), Date.now(), Date.now(), Date.now(), Date.now()];
  app.events.length = 0;
  app.handleCoreExit({ code: 1 });
  assert.ok(app.events.some((line) => line.includes("停止自动重启")));
  assert.equal(app.connected, false);
});

test("断线状态下的内核退出不触发恢复", () => {
  const app = makeApp();
  app.connected = false;
  app.handleCoreExit({ code: 1 });
  assert.equal(app.coreRestarts.length, 0);
});

test("网络指纹能识别换 Wi-Fi：IPv4 变化即算换网", () => {
  const wifiA = { type: "wifi", adapter: "Intel AX201" };
  const wifiB = { type: "wifi", adapter: "Intel AX201" };
  const a = networkFingerprint(wifiA, { WLAN: [{ address: "192.168.1.10", internal: false, family: "IPv4" }] });
  const b = networkFingerprint(wifiB, { WLAN: [{ address: "192.168.2.10", internal: false, family: "IPv4" }] });
  assert.notEqual(a, b);
  const same = networkFingerprint(wifiA, { WLAN: [{ address: "192.168.1.10", internal: false, family: "IPv4" }] });
  assert.equal(a, same);
  // 回环地址不参与指纹，否则永远稳定不了
  const loopbackOnly = networkFingerprint(wifiA, { lo: [{ address: "127.0.0.1", internal: true, family: "IPv4" }] });
  assert.equal(loopbackOnly.includes("127.0.0.1"), false);
});
test("失效节点会被记住，恢复时优先挑没失效的", () => {
  const app = makeApp();
  app.markNodeDead("A");
  assert.equal(app.deadNodes.has("A"), true);
  assert.equal(app.pickRecoveryNode("A"), "B");
  // 全表都失效时不能返回空，否则恢复会退化成"随便连一个"
  app.markNodeDead("B");
  assert.equal(typeof app.pickRecoveryNode("A"), "string");
});

test("失效满十分钟后自动淡出，给节点恢复的机会", () => {
  const app = makeApp();
  app.deadNodes.set("A", Date.now() - 11 * 60 * 1000);
  app.markNodeDead("B");
  assert.equal(app.deadNodes.has("A"), false);
  assert.equal(app.deadNodes.has("B"), true);
});
