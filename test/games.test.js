import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import {
  detectGame, gameProfile, getGame, GAMES, gamesSignature, mergeScannedGames,
  registryKeywords, registryNameMatches, resolveProcesses, validateGamePath,
} from "../src/games.js";

test("游戏库包含 Steam 与主流游戏", () => {
  assert.ok(GAMES.length >= 300, "内置清单应覆盖几百款主流游戏，实际 " + GAMES.length);
  assert.equal(getGame("steam").name, "Steam 平台");
  assert.equal(getGame("cs2").name, "CS2");
  assert.ok(getGame("steam").processes.includes("steam.exe"));
});

test("清单里同时有国内网游与 Steam 自动抓取的游戏", () => {
  assert.ok(getGame("lol"), "英雄联盟");
  assert.ok(getGame("dnf"), "地下城与勇士");
  assert.ok(getGame("yuanmeng") === null, "手游条目不应该出现在电脑端清单里");
  const steamIds = GAMES.filter((game) => /^steam-\d+$/.test(game.id));
  assert.ok(steamIds.length >= 100, "Steam 热销榜抓取结果太少: " + steamIds.length);
  const sample = steamIds[0];
  assert.ok(sample.steamAppId > 0, sample.id + " 应该有 appid");
  assert.equal(getGame(sample.id).id, sample.id);
});

test("手游清单与电脑端分开放", () => {
  const raw = JSON.parse(fs.readFileSync(new URL("../shared/games-catalog.json", import.meta.url), "utf8"));
  assert.ok(Array.isArray(raw.android) && raw.android.length >= 20, "手游清单太少");
  for (const game of raw.android) {
    assert.ok(game.id && game.name && game.category, "手游条目缺字段: " + JSON.stringify(game).slice(0, 60));
    assert.ok(Array.isArray(game.packages));
  }
});

test("包含超级动物大逃杀与街霸 6", () => {
  const animal = getGame("superanimalroyale");
  assert.equal(animal.name, "超级动物大逃杀");
  assert.ok(animal.processes.includes("Super Animal Royale.exe"));
  const sf6 = getGame("sf6");
  assert.equal(sf6.name, "街霸6");
  assert.ok(sf6.processes.includes("StreetFighter6.exe"));
  assert.equal(sf6.steamAppId, 1364780, "Steam 游戏按 appid 识别，不靠目录名");
});

test("Steam 与游戏 profile 包含进程和域名", () => {
  const steam = gameProfile("steam");
  assert.ok(steam.processes.includes("steamwebhelper.exe"));
  assert.ok(steam.domains.includes("steampowered.com"));
  const cs2 = gameProfile("cs2");
  assert.deepEqual(cs2.processes, ["cs2.exe"]);
  assert.deepEqual(cs2.domains, []);
});

test("识别到的 exe 自动补成进程名：清单没写 exe 也能按进程分流", () => {
  assert.deepEqual(resolveProcesses({ id: "x", processes: [] }, {}, { path: "D:\\Games\\Foo\\FooGame.exe" }), ["FooGame.exe"]);
  assert.deepEqual(
    resolveProcesses({ id: "x", processes: ["launcher.exe"] }, { x: "D:\\Games\\Foo\\FooGame.exe" }, { path: "D:\\Games\\Foo\\FooGame.exe" }),
    ["launcher.exe", "FooGame.exe"],
    "手动指定的路径也要参与"
  );
});

test("没装的 Steam 游戏不去翻注册表和全盘目录", () => {
  // steam-730 是 CS2：本机没装时应快速返回 null，而不是走注册表 + 全盘探测。
  const started = Date.now();
  assert.equal(detectGame("steam-730", {}), null);
  assert.ok(Date.now() - started < 3000, "未安装判定的耗时应该很短");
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

test("注册表显示名带空格也能认：国际版把名字拆成单词（Zenless Zone Zero）", () => {
  const keywords = registryKeywords(getGame("zzz"));
  assert.equal(registryNameMatches(keywords, "Zenless Zone Zero"), true);
  assert.equal(registryNameMatches(keywords, "绝区零"), true, "国服的显示名照旧能认");
  assert.equal(registryNameMatches(registryKeywords(getGame("starrail")), "Honkai: Star Rail"), true);
  assert.equal(registryNameMatches(keywords, "HoYoPlay"), false, "启动器本体不能当成游戏");
  assert.equal(registryNameMatches([], "Zenless Zone Zero"), false);
});

test("二游国际服（HoYoPlay 装的）在清单里留有安装线索", () => {
  const zzz = getGame("zzz");
  assert.ok(zzz.pathHints.some((hint) => /HoYoPlay\\games\\ZenlessZoneZero Game/.test(hint)), "缺 HoYoPlay 目录线索");
  assert.ok(zzz.pathHints.some((hint) => /miHoYo Launcher/.test(hint)), "国服线索不能丢");
  assert.ok(zzz.aliases.includes("ZenlessZoneZero"), "英文名参与搜索");
  assert.ok(getGame("genshin").pathHints.some((hint) => /HoYoPlay/.test(hint)), "原神国际服同样要认");
  assert.ok(getGame("starrail").pathHints.some((hint) => /HoYoPlay/.test(hint)), "星铁国际服同样要认");
});

test("后台扫描结果要能把新装的游戏加进列表（以前只更新已有条目）", () => {
  const current = [{ id: "steam", name: "Steam 平台", installed: true, detectedPath: "C:\\Steam\\steam.exe", icon: "/game-icons/steam.png" }];
  const scanned = [
    { id: "steam", name: "Steam 平台", installed: true, detectedPath: "C:\\Steam\\steam.exe", icon: "", processes: ["steam.exe"] },
    { id: "zzz", name: "绝区零", installed: true, detectedPath: "D:\\Game\\HoYoPlay\\games\\ZenlessZoneZero Game\\ZenlessZoneZero.exe", icon: "", processes: ["ZenlessZoneZero.exe"] },
    { id: "cs2", name: "CS2", installed: false, detectedPath: null },
  ];
  const merged = mergeScannedGames(current, scanned);
  assert.deepEqual(merged.map((game) => game.id), ["steam", "zzz"], "已装的绝区零要加进来且排库内顺序在前");
  assert.equal(merged[0].icon, "/game-icons/steam.png", "已有图标不被扫描结果覆盖");
  assert.deepEqual(merged[1].processes, ["ZenlessZoneZero.exe"]);
  assert.equal(mergeScannedGames([], scanned).length, 2, "未安装的条目不该进列表");
});

test("列表指纹：路径或游戏变化才算变，避免左栏无谓重建", () => {
  const one = [{ id: "zzz", detectedPath: "D:\\a\\ZenlessZoneZero.exe" }];
  const two = [{ id: "zzz", detectedPath: "D:\\a\\ZenlessZoneZero.exe" }];
  assert.equal(gamesSignature(one), gamesSignature(two));
  assert.notEqual(gamesSignature(one), gamesSignature([{ id: "zzz", detectedPath: "D:\\b\\ZenlessZoneZero.exe" }]));
  assert.notEqual(gamesSignature(one), gamesSignature([...one, { id: "genshin", detectedPath: "D:\\c\\GenshinImpact.exe" }]));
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
