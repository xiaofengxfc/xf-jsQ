import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { appendWithRotation, rotateIfNeeded } from "../src/log-rotate.js";

function tempFile(name) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "xf-log-"));
  return path.join(dir, name);
}

test("日志没到上限就不轮转", () => {
  const file = tempFile("app.log");
  fs.writeFileSync(file, "少量内容", "utf8");
  assert.equal(rotateIfNeeded(file, 1024), false);
  assert.equal(fs.existsSync(file + ".1"), false);
});

test("日志超过上限就轮转，只留一份历史", () => {
  const file = tempFile("core.log");
  fs.writeFileSync(file, "x".repeat(3000), "utf8");
  assert.equal(rotateIfNeeded(file, 1024), true, "超过 1KB 应该轮转");
  assert.equal(fs.existsSync(file), false, "原文件应被移走");
  assert.equal(fs.existsSync(file + ".1"), true, "应该留下 .1 归档");
  assert.equal(fs.statSync(file + ".1").size, 3000);
  // 再轮转一次：旧的 .1 被新的顶掉，不会无限堆积
  fs.writeFileSync(file, "y".repeat(3000), "utf8");
  assert.equal(rotateIfNeeded(file, 1024), true);
  assert.equal(fs.readFileSync(file + ".1", "utf8").length, 3000);
});

test("追加写入会先判断轮转，且能连写多行", () => {
  const file = tempFile("app.log");
  appendWithRotation(file, "第一行\n", 100);
  appendWithRotation(file, "第二行\n", 100);
  assert.equal(fs.readFileSync(file, "utf8"), "第一行\n第二行\n");
  // 续写到超过上限后再追加一次：老内容进 .1，新内容写进主文件
  appendWithRotation(file, "z".repeat(150), 100);
  assert.equal(fs.existsSync(file), true, "写进去的这一行还在主文件里");
  appendWithRotation(file, "after-rotate\n", 100);
  assert.equal(fs.existsSync(file + ".1"), true, "超过 100 字节后应该产生 .1 归档");
  assert.match(fs.readFileSync(file, "utf8"), /after-rotate/, "轮转后新内容写进主文件");
});

test("文件不存在时轮转不报错，也不会凭空建文件", () => {
  const file = tempFile("missing.log");
  assert.equal(rotateIfNeeded(file, 10), false);
  assert.equal(fs.existsSync(file), false);
});
