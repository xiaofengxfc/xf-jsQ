import test from "node:test";
import assert from "node:assert/strict";
import { changelogItems, formatBytes, formatReleaseDate, normalizeNotes, stripMarkdown, updateDialogDetail } from "../electron/update-notes.mjs";

const releaseNotes = [
  "## What's Changed",
  "",
  "* fix: 修复全局代理自己关闭 by @xiaofengxfc in https://github.com/xiaofengxfc/xf-jsQ/pull/12",
  "- 更新页与更新日志弹窗",
  "",
  "**Full Changelog**: https://github.com/xiaofengxfc/xf-jsQ/compare/v0.7.1...v0.7.2",
].join("\n");

test("release notes 清洗成纯文本：去掉标记、保留列表结构", () => {
  const text = stripMarkdown(releaseNotes);
  assert.ok(!text.includes("##"));
  assert.ok(!text.includes("**"));
  assert.match(text, /• fix: 修复全局代理自己关闭/);
  assert.match(text, /• 更新页与更新日志弹窗/);
  assert.ok(!text.includes("https://"), "链接地址不该整段留在更新日志里");
});

test("更新日志按行拆成「小标题 + 条目」", () => {
  const items = changelogItems(releaseNotes);
  const bullets = items.filter((item) => item.bullet).map((item) => item.text);
  assert.equal(bullets.length, 2);
  assert.match(bullets[0], /修复全局代理自己关闭/);
  assert.ok(items.some((item) => !item.bullet && item.text === "What's Changed"), "段落标题不能被当成条目");
});

test("electron-updater 的数组形态 releaseNotes 也能读", () => {
  const notes = normalizeNotes([{ version: "0.7.2", note: "- 修复 A\n- 修复 B" }, { version: "0.7.1", note: "修复 C" }]);
  assert.match(notes, /• 修复 A/);
  assert.match(notes, /修复 C/);
  assert.equal(changelogItems([{ version: "1", note: "* 只有一条" }]).length, 1);
});

test("弹窗正文写清版本、发布时间、包体积与逐条日志", () => {
  const detail = updateDialogDetail({
    version: "0.8.0",
    releaseDate: "2026-12-05T10:20:00.000Z",
    releaseNotes,
    size: 147 * 1024 * 1024,
  });
  assert.match(detail, /v0\.8\.0/);
  assert.match(detail, /发布于 2026-12-05/);
  assert.match(detail, /安装包约 147\.0 MB/);
  assert.match(detail, /更新日志/);
  assert.match(detail, /· fix: 修复全局代理自己关闭/);
});

test("没有更新日志时给出兜底说明，而不是一片空白", () => {
  const detail = updateDialogDetail({ version: "1.0.1" });
  assert.match(detail, /v1\.0\.1/);
  assert.match(detail, /稳定性改进/);
  assert.deepEqual(changelogItems(""), []);
});

test("字节与日期格式化", () => {
  assert.equal(formatBytes(0), "");
  assert.equal(formatBytes(2048), "2 KB");
  assert.equal(formatBytes(5 * 1024 * 1024), "5.0 MB");
  assert.equal(formatReleaseDate("bad"), "");
  assert.equal(formatReleaseDate("2026-01-02T03:04:05Z").length, 10);
});
