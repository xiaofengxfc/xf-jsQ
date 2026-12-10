import test from "node:test";
import assert from "node:assert/strict";
import { AutoSelector, GAME_ACTIVE_BYTES_PER_SEC, gameLineUnusable, gameWindowOf } from "../src/latency.js";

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
  // 对局流量正在跑：候选快一倍也不值得，游戏新开的会话会换出口 IP。
  const held = selector.update([row("A", 120), row("B", 60)], { gameRunning: true });
  assert.equal(held.changed, false);
  assert.equal(held.hold, "game-running");
  // 当前线路 900ms、候选 60ms：已经不能玩了，允许换走。
  const rescued = selector.update([row("A", 900), row("B", 60)], { gameRunning: true });
  assert.equal(rescued.changed, true);
  assert.equal(rescued.name, "B");
});

test("游戏没有对局流量时照常自动选路（大厅/排队/对局结束）", () => {
  for (const gameWindow of ["light", "idle"]) {
    const selector = new AutoSelector({ margin: 20, confirm: 1 });
    selector.update([row("A", 60), row("B", 120)], { gameWindow });
    const decision = selector.update([row("A", 120), row("B", 60)], { gameWindow });
    assert.equal(decision.changed, true, gameWindow + " 窗口下该换");
    assert.equal(decision.name, "B");
  }
});

test("流量窗口按 GAME 分组上的速率判定，读不到就按对局中算", () => {
  assert.equal(gameWindowOf(null), "active", "内核接口失败时宁可这轮不换");
  assert.equal(gameWindowOf({ connections: 0, bytesPerSec: 0 }), "idle");
  assert.equal(gameWindowOf({ connections: 2, bytesPerSec: 256 }), "light");
  assert.equal(gameWindowOf({ connections: 3, bytesPerSec: GAME_ACTIVE_BYTES_PER_SEC }), "active");
});

test("只在没有对局流量时才允许为速度换线", () => {
  assert.equal(gameLineUnusable(600, 60), true);
  assert.equal(gameLineUnusable(280, 60), false, "没到 300ms 不算不能玩");
  assert.equal(gameLineUnusable(600, 250), false, "只慢 2.4 倍，换了也没救");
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

test("高延迟线路上领先不到 20% 就不换，绝对差再多也一样", () => {
  const selector = new AutoSelector({ margin: 20, confirm: 1 });
  selector.update([row("A", 400), row("B", 900)]);
  // 差 30ms 看着够了，其实只改善 7.5%：换一次线要拆掉正在跑的会话，不值得。
  const held = selector.update([row("A", 400), row("B", 370)]);
  assert.equal(held.changed, false);
  assert.equal(held.hold, "not-worth");
  // 同样 30ms 绝对差，在 100ms 的线路上是 30%：这值得换。
  const swapped = selector.update([row("A", 100), row("B", 70)]);
  assert.equal(swapped.changed, true);
  assert.equal(swapped.name, "B");
});

test("绝对领先够了但相对领先不够时仍然保持", () => {
  const selector = new AutoSelector({ margin: 20, confirm: 1 });
  selector.update([row("A", 120), row("B", 300)]);
  // 60 → 55 只快 8%，绝对差 5ms 也不够；这条断言锁的是"两个门槛都要过"。
  const small = selector.update([row("A", 60), row("B", 55)]);
  assert.equal(small.changed, false);
  assert.equal(small.hold, "not-worth");
  // 45ms 时绝对差 15ms 仍不到 20ms，同样不换。
  const borderline = selector.update([row("A", 60), row("B", 45)]);
  assert.equal(borderline.changed, false);
  assert.equal(borderline.hold, "not-worth");
});

test("刚换走的线路回头时，相对门槛也一起提高", () => {
  const selector = new AutoSelector({ margin: 20, confirm: 1 });
  const base = 1_000_000;
  selector.update([row("A", 60), row("B", 500)], { now: base });
  assert.equal(selector.update([row("A", 500), row("B", 60)], { now: base + 1000 }).changed, true);
  // 回到 A（200→150）：绝对差 50ms 已经过了 30ms 的回头门槛，但只快 25%，不到 30%。
  const held = selector.update([row("A", 150), row("B", 200)], { now: base + 100_000 });
  assert.equal(held.changed, false);
  assert.equal(held.hold, "not-worth");
});

