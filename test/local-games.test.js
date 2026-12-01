import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { parseAppManifest, findSteamApp, listSteamApps } from "../src/steam.js";
import { pickGameExecutable, scanSteamGames } from "../src/local-games.js";

function makeSteamRoot() {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "xf-steam-"));
  const steamapps = path.join(root, "steamapps");
  const common = path.join(steamapps, "common");
  const gameDir = path.join(common, "Test Game");
  fs.mkdirSync(gameDir, { recursive: true });
  fs.writeFileSync(path.join(root, "steam.exe"), "MZ");
  fs.writeFileSync(path.join(steamapps, "libraryfolders.vdf"), '"libraryfolders"\n{\n\t"0"\n\t{\n\t\t"path"\t\t"' + root.replace(/\\/g, "\\\\") + '"\n\t}\n}\n');
  fs.writeFileSync(path.join(steamapps, "appmanifest_999999.acf"), [
    '"AppState"',
    "{",
    '\t"appid"\t\t"999999"',
    '\t"name"\t\t"Test Game"',
    '\t"StateFlags"\t\t"4"',
    '\t"installdir"\t\t"Test Game"',
    "}",
  ].join("\n"));
  fs.writeFileSync(path.join(gameDir, "TestGame.exe"), Buffer.alloc(512 * 1024, 1));
  fs.writeFileSync(path.join(gameDir, "unins000.exe"), Buffer.alloc(256 * 1024, 1));
  return { root, gameDir };
}

test("解析 appmanifest 得到 appid、名称与安装目录", () => {
  const parsed = parseAppManifest('"AppState"\n{\n "appid" "843380"\n "name" "Super Animal Royale"\n "StateFlags" "4"\n "installdir" "Super Animal Royale"\n}');
  assert.equal(parsed.appid, "843380");
  assert.equal(parsed.name, "Super Animal Royale");
  assert.equal(parsed.installdir, "Super Animal Royale");
  assert.equal(parsed.stateFlags, 4);
});

test("挑游戏本体时跳过卸载器和安装器", () => {
  const { root, gameDir } = makeSteamRoot();
  try {
    const exe = pickGameExecutable(gameDir, ["Test Game"]);
    assert.equal(path.basename(exe).toLowerCase(), "testgame.exe");
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});

test("扫描 Steam 库能找到本机游戏，并带上 appid", () => {
  const { root, gameDir } = makeSteamRoot();
  try {
    const apps = listSteamApps(root);
    assert.equal(apps.length, 1);
    assert.equal(apps[0].appid, "999999");
    const games = scanSteamGames({ steamRoot: root });
    const found = games.find((game) => game.appid === "999999");
    assert.ok(found, "应该扫到 Test Game");
    assert.equal(found.name, "Test Game");
    assert.equal(found.exePath, path.join(gameDir, "TestGame.exe"));
    assert.ok(found.processes.includes("TestGame.exe"));
    assert.equal(found.source, "steam");
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});

test("按游戏清单找到对应的 Steam appid", () => {
  const { root } = makeSteamRoot();
  try {
    const app = findSteamApp({ name: "Test Game", steamFolders: ["Test Game"], processes: ["TestGame.exe"] }, root);
    assert.equal(app.appid, "999999");
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});

test("空目录不会被当成游戏", () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "xf-empty-"));
  try {
    fs.writeFileSync(path.join(root, "readme.txt"), "x");
    assert.equal(pickGameExecutable(root, ["空目录"]), null);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});
