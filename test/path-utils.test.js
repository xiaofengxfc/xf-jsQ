import test from "node:test";
import assert from "node:assert/strict";
import { baseNameOf } from "../src/path-utils.js";
import { resolveProcesses } from "../src/games.js";

test("Windows 路径也能取到文件名（Linux CI 上同样成立）", () => {
  // path.basename 在 Linux 上会把整条 Windows 路径原样返回，这里不能用它。
  assert.equal(baseNameOf("D:\\Games\\Foo\\FooGame.exe"), "FooGame.exe");
  assert.equal(baseNameOf("C:\\Program Files\\Steam\\steam.exe"), "steam.exe");
  assert.equal(baseNameOf("/opt/games/foo/bar.exe"), "bar.exe");
  assert.equal(baseNameOf("FooGame.exe"), "FooGame.exe");
  assert.equal(baseNameOf(""), "");
  assert.equal(baseNameOf(null), "");
});

test("带引号的路径也能取到文件名", () => {
  assert.equal(baseNameOf('"D:\\Games\\Foo\\FooGame.exe"'), "FooGame.exe");
});

test("识别到的 exe 补进程名在任意平台都只取文件名", () => {
  assert.deepEqual(
    resolveProcesses({ id: "x", processes: [], exeNames: [] }, {}, { path: "D:\\Games\\Foo\\FooGame.exe" }),
    ["FooGame.exe"],
    "Linux 上跑测试也要得到 FooGame.exe，不能是整条路径"
  );
});
