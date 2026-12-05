import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { SHARED_DIR, ANDROID_SHARED_DIR, CATALOG_FILE, ANDROID_CATALOG_FILE, ANDROID_REGIONS_FILE } from "../scripts/sync-shared.mjs";
import { SERVER_REGION_DATA } from "../shared/server-regions.js";

test("手机端 shared/ 副本与唯一源一致（防止漂移）", () => {
  const files = fs.readdirSync(SHARED_DIR).filter((name) => name.endsWith(".js"));
  assert.ok(files.length > 0, "shared/ 里应有模块");
  for (const name of files) {
    const source = fs.readFileSync(path.join(SHARED_DIR, name), "utf8");
    const copyPath = path.join(ANDROID_SHARED_DIR, name);
    assert.ok(fs.existsSync(copyPath), name + " 缺少手机端副本，请运行 npm run sync-shared");
    assert.equal(fs.readFileSync(copyPath, "utf8"), source, name + " 与唯一源不一致，请运行 npm run sync-shared");
  }
});
test("手机端游戏清单副本与唯一源一致（只带 android 那一半）", () => {
  assert.ok(fs.existsSync(ANDROID_CATALOG_FILE), "缺少 assets/www/catalog.json，请运行 npm run sync-shared");
  const source = JSON.parse(fs.readFileSync(CATALOG_FILE, "utf8"));
  const copy = JSON.parse(fs.readFileSync(ANDROID_CATALOG_FILE, "utf8"));
  assert.deepEqual(copy.android, source.android, "手游清单与唯一源不一致，请运行 npm run sync-shared");
  assert.ok(copy.android.length >= 20, "手游清单太少");
  assert.equal(copy.pc, undefined, "APK 里不该带几百款 PC 游戏");
});

test("手机端区服表副本与唯一源一致（Kotlin 读它识别节点区域）", () => {
  assert.ok(fs.existsSync(ANDROID_REGIONS_FILE), "缺少 assets/www/regions.json，请运行 npm run sync-shared");
  const copy = JSON.parse(fs.readFileSync(ANDROID_REGIONS_FILE, "utf8"));
  assert.deepEqual(copy, JSON.parse(JSON.stringify(SERVER_REGION_DATA)), "区服表与唯一源不一致，请运行 npm run sync-shared");
  assert.ok(copy.rules.length >= 20, "区域关键词太少");
  assert.ok(copy.games.genshin && copy.games.genshin.length >= 2, "区服表里应有原神这类多区服游戏");
});
