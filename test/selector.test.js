import test from "node:test";
import assert from "node:assert/strict";
import { AutoSelector } from "../src/latency.js";

const row = (name, score, avg = score) => ({ name, score, avg, min: avg, jitter: 0, loss: 0 });

test("初始选择最快节点", () => {
  const selector = new AutoSelector({ margin: 20, confirm: 2 });
  const decision = selector.update([row("A", 80), row("B", 40)]);
  assert.equal(decision.changed, true);
  assert.equal(decision.name, "B");
});

test("小幅领先不切换，需要超过阈值", () => {
  const selector = new AutoSelector({ margin: 20, confirm: 2 });
  selector.update([row("A", 80), row("B", 40)]);
  const decision = selector.update([row("A", 80), row("B", 70)]);
  assert.equal(decision.changed, false);
});

test("大幅领先需要连续两轮确认", () => {
  const selector = new AutoSelector({ margin: 20, confirm: 2 });
  selector.update([row("A", 100), row("B", 200)]);
  const first = selector.update([row("A", 200), row("B", 120)]);
  assert.equal(first.changed, false);
  const second = selector.update([row("A", 200), row("B", 120)]);
  assert.equal(second.changed, true);
  assert.equal(second.name, "B");
});

test("当前节点失效时切换", () => {
  const selector = new AutoSelector({ margin: 20, confirm: 1 });
  selector.update([row("A", 40), row("B", 80)]);
  const decision = selector.update([{ ...row("A", Infinity, null), score: Infinity, avg: null }, row("B", 60)]);
  assert.equal(decision.changed, true);
  assert.equal(decision.name, "B");
});
