import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { resolveSteamRoot, steamInfo, validateExecutable } from "../src/steam.js";

function tempSteam() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "xf-steam-"));
  fs.writeFileSync(path.join(dir, "steam.exe"), "MZ");
  return dir;
}

test("识别 Steam 安装目录和 steam.exe 路径", () => {
  const dir = tempSteam();
  try {
    assert.equal(resolveSteamRoot(dir), dir);
    assert.equal(resolveSteamRoot(path.join(dir, "steam.exe")), dir);
    const info = steamInfo(dir);
    assert.equal(info.installed, true);
    assert.equal(info.steamPath, dir);
    assert.equal(info.steamExe, path.join(dir, "steam.exe"));
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("无效路径不会被识别为 Steam", () => {
  assert.equal(resolveSteamRoot("Z:\\definitely-not-steam"), null);
});

test("可执行文件校验拒绝非 exe", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "xf-exe-"));
  try {
    const txt = path.join(dir, "readme.txt");
    fs.writeFileSync(txt, "x");
    assert.throws(() => validateExecutable(txt), /\.exe/);
    assert.throws(() => validateExecutable(path.join(dir, "missing.exe")), /不存在/);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
