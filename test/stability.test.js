import test from "node:test";
import "./setup.mjs";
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
  app.selector = { current: "A", reset() {}, noteSelected() {}, recordSwitch() {} };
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

test("自动恢复失败会再排一次重试，而不是把加速永远停在已断开", async () => {
  const app = makeApp();
  app.connect = async () => { throw new Error("TUN 网卡还没释放"); };
  app.settleUsage = () => {};
  await app.recover("网络变化");
  assert.ok(app.recoverRetryTimer, "重建失败后必须留一次重试，否则心跳已停、加速再也回不来");
  assert.match(String(app.lastError), /自动恢复失败/);
  app.cancelRecoverRetry();
  assert.equal(app.recoverRetryTimer, null, "用户断开/退出时要把重试清掉，不能在断开后又自己连上");
});

test("恢复成功后不留下重试定时器", async () => {
  const app = makeApp();
  app.connect = async () => ({ ok: true });
  app.settleUsage = () => {};
  await app.recover("内核退出");
  assert.equal(app.recoverRetryTimer, null);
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

test("用内核收发总量判断代理上有没有流量在跑（决定要不要排全量测速）", async () => {
  const app = Object.create(AcceleratorApp.prototype);
  let calls = 0;
  app.core = {
    running: true,
    trafficTotals: async () => {
      calls += 1;
      return calls === 1 ? { download: 0, upload: 0 } : { download: 900 * 1024, upload: 100 * 1024 };
    },
  };
  assert.equal(await app.networkBusy(300 * 1024, 10), true, "一秒一千多 KB 说明用户在下载/看视频");
  app.core = { running: true, trafficTotals: async () => ({ download: 4096, upload: 0 }) };
  assert.equal(await app.networkBusy(300 * 1024, 10), false);
  // 读不到速率时按空闲处理，否则一次接口抖动会让后台测速彻底停掉。
  app.core = { running: true, trafficTotals: async () => { throw new Error("内核接口超时"); } };
  assert.equal(await app.networkBusy(300 * 1024, 10), false);
  app.core = { running: false };
  assert.equal(await app.networkBusy(), false);
});

test("连接稳定两分钟后把自愈额度还回去，避免偶发重建把额度耗光后直接断开", async () => {
  const app = makeApp();
  app.recoverCount = 4;
  app.lastRecoverAt = Date.now() - 3 * 60 * 1000;
  app.core = { request: async () => ({}), proxyDelay: async () => 20 };
  app.recordLatency = () => {};
  await app.checkHealth();
  assert.equal(app.recoverCount, 0);
  // 刚恢复没多久就不要再还额度，否则频繁重建会变成无限重连。
  app.recoverCount = 4;
  app.lastRecoverAt = Date.now() - 5000;
  await app.checkHealth();
  assert.equal(app.recoverCount, 4);
});

test("轻量轮顺带刷新最优候选，换线判断不再用几分钟前的旧数据", async () => {
  const app = makeApp();
  app.latencies = new Map([
    ["A", { name: "A", avg: 120, score: 120 }],
    ["B", { name: "B", avg: 80, score: 80 }],
    ["C", { name: "C", avg: 90, score: 90 }],
  ]);
  app.selected = "A";
  app.core = { running: true, proxyDelay: async (name) => ({ A: 118, B: 60, C: 95 }[name]) };
  const probed = await app.probeCandidateNodes();
  assert.deepEqual(probed, ["B", "C"], "只探最优的两条候选，不动当前线路");
  assert.ok(app.latencies.get("B").avg < 80, "候选的实时延迟要并进统计");
});

test("候选探不通不改写旧数据，也不会把当前线路判死", async () => {
  const app = makeApp();
  app.latencies = new Map([
    ["A", { name: "A", avg: 120, score: 120 }],
    ["B", { name: "B", avg: 80, score: 80 }],
  ]);
  app.nodeFailures = 0;
  app.core = { running: true, proxyDelay: async () => { throw new Error("超时"); } };
  await app.probeCandidateNodes();
  assert.equal(app.latencies.get("B").avg, 80, "一次没测通先留着上一轮结果");
  assert.equal(app.latencies.get("B").failStreak, 1);
  assert.equal(app.deadNodes.size, 0);
  assert.equal(app.nodeFailures, 0, "候选失败不该算到当前线路上");
});

test("心跳探到的延迟并入统计，不把上一轮的抖动与丢包抹平", () => {
  const app = makeApp();
  app.latencies = new Map([["A", { name: "A", avg: 100, jitter: 30, loss: 0.2, score: 500, samples: 3 }]]);
  app.recordLatency("A", 140);
  const record = app.latencies.get("A");
  assert.ok(record.avg > 100 && record.avg < 140, "按权重收敛，不是直接取 140");
  assert.ok(record.jitter > 0, "抖动不能被一次探测清零");
  assert.ok(record.loss > 0, "丢包惩罚不能被一次成功抹掉");
});
