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

test("游戏正在运行时不为速度换线，只有当前线路烂到不能玩才换走", () => {
  const selector = new AutoSelector({ margin: 20, confirm: 1 });
  selector.update([row("A", 60), row("B", 120)]);
  // 游戏里换一次线就是掉一次线：候选快一倍也不值得。
  const held = selector.update([row("A", 120), row("B", 60)], { gameRunning: true });
  assert.equal(held.changed, false);
  assert.equal(held.hold, "game-running");
  // 当前线路 900ms、候选 60ms：已经不能玩了，允许换走。
  const rescued = selector.update([row("A", 900), row("B", 60)], { gameRunning: true });
  assert.equal(rescued.changed, true);
  assert.equal(rescued.name, "B");
});

test("换线后冷却期内不再换，冷却结束才允许再切", () => {
  const selector = new AutoSelector({ margin: 20, confirm: 1 });
  const base = 1_000_000;
  selector.update([row("A", 60), row("B", 100)], { now: base });
  const first = selector.update([row("A", 200), row("B", 60)], { now: base + 1000 });
  assert.equal(first.changed, true);
  // 刚换到 B，又冒出更快的 C：冷却期内只记录、不切换。
  const cooling = selector.update([row("B", 200), row("C", 60)], { now: base + 20_000 });
  assert.equal(cooling.changed, false);
  assert.equal(cooling.hold, "cooling");
  // 冷却结束后同样两轮确认就该切过去。
  const later = selector.update([row("B", 200), row("C", 60)], { now: base + 100_000 });
  assert.equal(later.changed, true);
  assert.equal(later.name, "C");
});

test("刚被换走的线路要赢回来需要更大的领先幅度", () => {
  const selector = new AutoSelector({ margin: 20, confirm: 1 });
  const base = 1_000_000;
  selector.update([row("A", 60), row("B", 500)], { now: base });
  // 换到 B，A 记成"刚离开"。
  assert.equal(selector.update([row("A", 500), row("B", 60)], { now: base + 1000 }).changed, true);
  // A 只快 25 分（B 100 vs A 75）：平时够门槛，回头要 30 分才算。
  const held = selector.update([row("A", 75), row("B", 100)], { now: base + 100_000 });
  assert.equal(held.changed, false);
  assert.equal(held.hold, "not-worth");
});

test("当前线路没有可用数据时直接救回来，不等冷却", () => {
  const selector = new AutoSelector({ margin: 20, confirm: 1 });
  const base = 1_000_000;
  selector.update([row("A", 60), row("B", 500)], { now: base });
  selector.update([row("A", 500), row("B", 60)], { now: base + 1000 });
  // 刚换到的 B 这一轮没测通：换线属于"救"，不受冷却与确认限制。
  const rescue = selector.update([{ ...row("B", Infinity, null), score: Infinity, avg: null }, row("C", 90)], { now: base + 2000 });
  assert.equal(rescue.changed, true);
  assert.equal(rescue.name, "C");
});
