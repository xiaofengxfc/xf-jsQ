import test from "node:test";
import assert from "node:assert/strict";
import { measureNode, measureAll, AutoSelector } from "../src/latency.js";

function fakeCore(delays) {
  return {
    calls: [],
    async proxyDelay(name) {
      this.calls.push(name);
      const value = delays[name];
      if (value === undefined) throw new Error("超时");
      return value;
    },
  };
}

test("测速只采信内核真实往返延迟", async () => {
  const core = fakeCore({ a: 60 });
  const result = await measureNode(core, { name: "a", type: "vless", server: "1.1.1.1", port: 443 }, { samples: 2 });
  assert.equal(result.avg, 60);
  assert.equal(result.min, 60);
  assert.equal(result.loss, 0);
  assert.deepEqual(core.calls, ["a", "a"]);
});

test("全部样本失败时记为不可用，不会退化成任何 TCP 猜测值", async () => {
  const core = fakeCore({});
  const result = await measureNode(core, { name: "dead", type: "vless", server: "1.1.1.1", port: 443 }, { samples: 2 });
  assert.equal(result.avg, null);
  assert.equal(result.loss, 1);
  assert.equal(result.score, Number.POSITIVE_INFINITY);
  assert.equal(result.entryMs, null);
});

test("测速结果逐条回填，不必等整轮结束", async () => {
  const core = fakeCore({ a: 60, b: 80, c: 100 });
  const seen = [];
  const results = await measureAll(core, [
    { name: "a", type: "vless", server: "1.1.1.1", port: 443 },
    { name: "b", type: "vless", server: "2.2.2.2", port: 443 },
    { name: "c", type: "vless", server: "3.3.3.3", port: 443 },
  ], { samples: 1, concurrency: 2, onResult: (result, done, total) => seen.push([result.name, done, total]) });
  assert.equal(seen.length, 3);
  assert.deepEqual(seen.map((item) => item[1]), [1, 2, 3]);
  assert.ok(seen.every((item) => item[2] === 3));
  assert.equal(results.length, 3);
  assert.equal(results[0].name, "a");
});

test("单条测速失败会记录原因，不会抛掉整轮", async () => {
  const core = fakeCore({ a: 60 });
  const results = await measureAll(core, [
    { name: "a", type: "vless", server: "1.1.1.1", port: 443 },
    { name: "dead", type: "vmess", server: "2.2.2.2", port: 80 },
  ], { samples: 1, concurrency: 2 });
  const dead = results.find((item) => item.name === "dead");
  assert.equal(dead.avg, null);
  assert.deepEqual(dead.errors, ["超时"]);
});

test("入口握手时间不参与综合分", async () => {
  const core = fakeCore({ a: 100, b: 100 });
  const [a, b] = await measureAll(core, [
    { name: "a", type: "vless", server: "1.1.1.1", port: 443 },
    { name: "b", type: "vless", server: "2.2.2.2", port: 443 },
  ], { samples: 1 });
  // 两个节点真实往返一样时综合分必须一样，即使它们的入口物理距离差别很大。
  assert.equal(a.score, b.score);
});

test("选路只看真实延迟，忽略入口握手字段", () => {
  const selector = new AutoSelector({ margin: 10, confirm: 1 });
  const decision = selector.update([
    { name: "近入口但走不通", avg: 300, jitter: 0, loss: 0, score: 300, entryMs: 5 },
    { name: "远入口但线路好", avg: 80, jitter: 0, loss: 0, score: 80, entryMs: 180 },
  ]);
  assert.equal(decision.changed, true);
  assert.equal(decision.name, "远入口但线路好");
});
