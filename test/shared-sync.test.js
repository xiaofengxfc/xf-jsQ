import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { SHARED_DIR, ANDROID_SHARED_DIR } from "../scripts/sync-shared.mjs";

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
