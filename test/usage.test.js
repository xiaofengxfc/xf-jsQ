import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { markSessionStart, readUsage, recoverDanglingSegment, settleSegment, writeUsage } from "../src/usage.js";

function tempDir() {
  return fs.mkdtempSync(path.join(os.tmpdir(), "xf-usage-"));
}

test("没有统计文件时从零开始", () => {
  const stats = readUsage(tempDir());
  assert.equal(stats.totalMs, 0);
  assert.equal(stats.sessions, 0);
  assert.equal(stats.since, null);
});

test("断开会把这一段累加进总量", () => {
  const dir = tempDir();
  const start = 1000;
  const stats = settleSegment(dir, start, start + 1500);
  assert.equal(stats.totalMs, 1500);
  assert.equal(stats.sessions, 1);
  assert.equal(stats.since, null);
  // 再连一段：累加而不是覆盖
  const again = settleSegment(dir, 5000, 5000 + 250);
  assert.equal(again.totalMs, 1750);
  assert.equal(again.sessions, 2);
});

test("连接时写下的起始时刻能被下次启动补账", () => {
  const dir = tempDir();
  const start = Date.now();
  markSessionStart(dir, start);
  assert.ok(readUsage(dir).since, "连接后应该记下 since");
  const recovered = recoverDanglingSegment(dir, start + 900);
  assert.equal(recovered.totalMs, 900, "进程被杀后要补上这一段");
  assert.equal(recovered.since, null, "补完要清掉 since，避免重复记");
  // 再补一次不应重复累加
  const again = recoverDanglingSegment(dir, start + 900);
  assert.equal(again.totalMs, 900);
});

test("没有残留 since 时补账不动总量", () => {
  const dir = tempDir();
  writeUsage(dir, { totalMs: 4000, sessions: 3, lastAt: null, since: null });
  const stats = recoverDanglingSegment(dir, Date.now());
  assert.equal(stats.totalMs, 4000);
  assert.equal(stats.sessions, 3);
});

test("单段超过 24 小时按 24 小时封顶", () => {
  const dir = tempDir();
  const start = 1000;
  const oneDay = 24 * 60 * 60 * 1000;
  const stats = settleSegment(dir, start, start + oneDay * 3);
  assert.equal(stats.totalMs, oneDay, "睡眠/时钟跳变不该把一年都记进去");
});

test("时钟回拨或没有开始时刻时不记账", () => {
  const dir = tempDir();
  const stats = settleSegment(dir, 5000, 4000);
  assert.equal(stats.totalMs, 0);
  assert.equal(stats.sessions, 0);
  const none = settleSegment(dir, null, Date.now());
  assert.equal(none.totalMs, 0);
});

test("统计文件损坏时按全新开始，不崩", () => {
  const dir = tempDir();
  fs.writeFileSync(path.join(dir, "usage.json"), "{坏数据", "utf8");
  assert.equal(readUsage(dir).totalMs, 0);
  const stats = settleSegment(dir, 100, 100 + 60);
  assert.equal(stats.totalMs, 60);
});
