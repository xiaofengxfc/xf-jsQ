#!/usr/bin/env node
// 零依赖的代码规范检查：不引 eslint（装依赖会拖慢 CI、也容易和现有风格打架），
// 只查那些"看见了就必须改"的问题：语法错误、行尾空格、缩进里混 TAB、遗留的调试语句。
import fs from "node:fs";
import path from "node:path";
import { spawnSync } from "node:child_process";

const ROOT = path.join(path.dirname(new URL(import.meta.url).pathname.replace(/^\/([A-Za-z]:)/, "$1")), "..");
const DIRS = ["src", "shared", "electron", "scripts", "test"];
const problems = [];

function filesUnder(dir) {
  const out = [];
  const full = path.join(ROOT, dir);
  if (!fs.existsSync(full)) return out;
  for (const entry of fs.readdirSync(full, { withFileTypes: true })) {
    const next = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      if (entry.name === "node_modules" || entry.name === "catalog") continue;
      out.push(...filesUnder(next));
      continue;
    }
    if (!/\.(js|mjs)$/.test(entry.name)) continue;
    out.push(next);
  }
  return out;
}

for (const dir of DIRS) {
  for (const rel of filesUnder(dir)) {
    const file = path.join(ROOT, rel);
    const text = fs.readFileSync(file, "utf8");
    const lines = text.split(/\r?\n/);

    // 1) 语法：node --check 是唯一权威的判定，别自己写解析器。
    const check = spawnSync(process.execPath, ["--check", file], { encoding: "utf8" });
    if (check.status !== 0) {
      problems.push(rel + ": 语法错误\n" + String(check.stderr || "").split("\n").slice(0, 4).join("\n"));
      continue;
    }

    for (const [index, line] of lines.entries()) {
      const where = rel + ":" + (index + 1);
      // 2) 行尾空格（含 CRLF 残留的 CR）
      if (/[ \t]+$/.test(line)) problems.push(where + ": 行尾有多余空白");
      // 3) 缩进用 TAB 而不是空格
      if (/^\t/.test(line)) problems.push(where + ": 用空格缩进，不要用 TAB");
      // 4) 遗留调试语句
      if (/^\s*(debugger;|console\.log\(\))\s*$/.test(line)) problems.push(where + ": 遗留调试语句");
    }
  }
}

if (problems.length) {
  console.error("代码规范检查未通过（" + problems.length + " 处）：");
  for (const item of problems.slice(0, 40)) console.error("  " + item);
  if (problems.length > 40) console.error("  … 还有 " + (problems.length - 40) + " 处");
  process.exit(1);
}
console.log("代码规范检查通过");
