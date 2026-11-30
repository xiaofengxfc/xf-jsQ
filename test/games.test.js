import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { detectGame, gameProfile, getGame, GAMES, registryKeywords, validateGamePath } from "../src/games.js";

test("游戏库包含 Steam 与主流游戏", () => {
  assert.ok(GAMES.length >= 12);
  assert.equal(getGame("steam").name, "Steam 平台");
  assert.equal(getGame("cs2").name, "CS2");
  assert.ok(getGame("steam").processes.includes("steam.exe"));
});

test("包含超级大动物逃杀与街霸 6", () => {
  const animal = getGame("superanimalroyale");
  assert.equal(animal.name, "超级大动物逃杀");
  assert.ok(animal.processes.includes("Super Animal Royale.exe"));
  const sf6 = getGame("sf6");
  assert.equal(sf6.name, "街霸6");
  assert.ok(sf6.processes.includes("StreetFighter6.exe"));
});

test("Steam 与游戏 profile 包含进程和域名", () => {
  const steam = gameProfile("steam");
  assert.ok(steam.processes.includes("steamwebhelper.exe"));
  assert.ok(steam.domains.includes("steampowered.com"));
  const cs2 = gameProfile("cs2");
  assert.deepEqual(cs2.processes, ["cs2.exe"]);
  assert.deepEqual(cs2.domains, []);
});

test("注册表关键词：清单没写 keywords 时用游戏名和路径线索兜底", () => {
  const cs2 = registryKeywords(getGame("cs2"));
  assert.ok(cs2.includes("CS2"));
  assert.ok(cs2.includes("Counter-Strike Global Offensive"));
  const explicit = registryKeywords({ name: "x", keywords: ["League"], pathHints: ["Riot Games/League of Legends"] });
  assert.deepEqual(explicit, ["League"], "显式 keywords 优先");
  assert.deepEqual(registryKeywords(null), []);
  assert.deepEqual(registryKeywords({ name: "x", pathHints: [] }), [], "过短的名字不参与匹配");
});

test("手动保存的游戏路径优先使用", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "xf-game-"));
  const exe = path.join(dir, "cs2.exe");
  fs.writeFileSync(exe, "MZ");
  try {
    const detected = detectGame("cs2", { cs2: exe });
    assert.equal(detected.path, exe);
    assert.equal(detected.source, "manual");
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("游戏路径校验拒绝非 exe", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "xf-game-"));
  const txt = path.join(dir, "game.txt");
  fs.writeFileSync(txt, "x");
  try {
    assert.throws(() => validateGamePath(txt), /\.exe/);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
