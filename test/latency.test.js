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
