import test from "node:test";
import assert from "node:assert/strict";
import { shouldRunFullTest } from "../src/app.js";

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
