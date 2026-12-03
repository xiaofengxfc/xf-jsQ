import test from "node:test";
import assert from "node:assert/strict";
import {
  normalizeProcessName,
  isUnderDirs,
  findGameProcess,
  parsePowerShellSnapshot,
  parseTasklistSnapshot,
  snapshotProcesses,
  invalidateProcessCache,
} from "../src/processes.js";

const CS2 = "D:\\Games\\CS2\\cs2.exe";
const ZZZ = "D:\\Games\\ZZZ\\Game\\ZenlessZoneZero.exe";

test("进程名归一：大小写、扩展名、完整路径都不影响比较", () => {
  assert.equal(normalizeProcessName("CS2.EXE"), "cs2");
  assert.equal(normalizeProcessName(CS2), "cs2");
  assert.equal(normalizeProcessName("  ZenlessZoneZero.exe "), "zenlesszonezero");
  assert.equal(normalizeProcessName(""), "");
});

test("安装目录匹配包含子目录，且不会误伤同名前缀", () => {
  assert.equal(isUnderDirs(CS2, ["D:\\Games\\CS2"]), true);
  assert.equal(isUnderDirs("d:\\games\\cs2\\cs2.exe", ["D:\\Games\\CS2\\"]), true);
  assert.equal(isUnderDirs("D:\\Games\\CS2Extra\\cs2.exe", ["D:\\Games\\CS2"]), false);
  assert.equal(isUnderDirs("", ["D:\\Games\\CS2"]), false);
});

test("启动器换名拉起：进程名对不上也能按安装目录认出来", () => {
  const items = [
    { name: "steam", exe: "steam.exe", path: "D:\\Steam\\steam.exe" },
    { name: "zenlesszonezero", exe: "zenlesszonezero.exe", path: ZZZ },
  ];
  // 清单里写的是启动器名字，真实跑的是另一个 exe
  const hit = findGameProcess(items, { processes: ["launcher.exe"], dirs: ["D:\\Games\\ZZZ"] });
  assert.equal(hit.name, "zenlesszonezero");
});

test("名字命中优先于目录，避免把同一目录下的启动器当成本体", () => {
  const items = [
    { name: "launcher", exe: "launcher.exe", path: "D:\\Games\\ZZZ\\launcher.exe" },
    { name: "zenlesszonezero", exe: "zenlesszonezero.exe", path: ZZZ },
  ];
  const hit = findGameProcess(items, { processes: ["ZenlessZoneZero.exe"], dirs: ["D:\\Games\\ZZZ"] });
  assert.equal(hit.name, "zenlesszonezero");
});

test("没在跑就是 null，空快照不崩", () => {
  assert.equal(findGameProcess([], { processes: ["cs2.exe"] }), null);
  assert.equal(findGameProcess([{ name: "explorer", path: "" }], { processes: ["cs2.exe"] }), null);
  assert.equal(findGameProcess(null, { processes: ["cs2.exe"] }), null);
});

test("解析 Get-Process 快照：单个对象与数组都要能读", () => {
  const asArray = JSON.stringify([{ n: "cs2", p: CS2 }]);
  const one = parsePowerShellSnapshot(asArray);
  assert.equal(one.length, 1);
  assert.equal(one[0].name, "cs2");
  assert.equal(one[0].path, CS2);
  const packed = JSON.stringify({ n: "steam", p: "D:\\Steam\\steam.exe" });
  const singleObject = parsePowerShellSnapshot(packed);
  assert.equal(singleObject.length, 1);
  assert.equal(parsePowerShellSnapshot("").length, 0);
  assert.equal(parsePowerShellSnapshot("not json").length, 0);
});

test("tasklist 兜底只保留名字，也能匹配游戏", () => {
  const text = ['"cs2.exe","1234","Console","1","100,000 K"', '"steam.exe","99","Console","1","10,000 K"'].join("\r\n");
  const items = parseTasklistSnapshot(text);
  assert.equal(items.length, 2);
  assert.equal(findGameProcess(items, { processes: ["CS2.EXE"] }).name, "cs2");
});

test("快照有缓存，force 才会重新取（避免每次轮询都起 PowerShell）", () => {
  invalidateProcessCache();
  let calls = 0;
  const run = () => { calls += 1; return [{ name: "cs2", exe: "cs2.exe", path: CS2 }]; };
  snapshotProcesses({ run, now: 1000, force: true });
  snapshotProcesses({ run, now: 1500 });
  assert.equal(calls, 1);
  snapshotProcesses({ run, now: 5000 });
  assert.equal(calls, 2);
  invalidateProcessCache();
});
