import test from "node:test";
import assert from "node:assert/strict";
import { trayLabel, trayMenuModel, menuTemplate } from "../electron/tray.mjs";

test("未连接时托盘显示「未加速」", () => {
  assert.equal(trayLabel(null), "无法连接本地服务");
  assert.equal(trayLabel({ connected: false }), "未加速");
});

test("已连接时显示范围与当前节点", () => {
  const global = trayLabel({ connected: true, globalProxy: true, selected: "香港01" });
  assert.equal(global, "全局加速 · 香港01");
  const game = trayLabel({ connected: true, globalProxy: false, selected: "日本02" });
  assert.equal(game, "游戏加速 · 日本02");
  // 没选节点时回退「自动选择」
  assert.equal(trayLabel({ connected: true, selected: null }), "游戏加速 · 自动选择");
});

test("按区服加速时托盘带上区服名", () => {
  const label = trayLabel({ connected: true, selected: "香港01", region: { id: "asia", name: "亚服" } });
  assert.equal(label, "游戏加速 · 亚服 · 香港01");
});

test("未连接时菜单没有「断开加速」", () => {
  const model = trayMenuModel({ connected: false });
  const ids = model.map((item) => item.id);
  assert.ok(ids.includes("show"), "总有打开主界面");
  assert.ok(ids.includes("quit"), "总有退出");
  assert.ok(!ids.includes("disconnect"), "没连上就不该给断开");
});

test("已连接时菜单多一个「断开加速」", () => {
  const model = trayMenuModel({ connected: true, selected: "n1" });
  const ids = model.map((item) => item.id);
  assert.ok(ids.includes("disconnect"));
  // 顺序：状态 → 打开主界面 → 断开 → 退出
  assert.deepEqual(ids.filter((id) => id !== "sep-1" && id !== "sep-2"), ["status", "show", "disconnect", "quit"]);
});

test("纯数据模型转成 Electron 模板：分隔线、禁用状态项、点击回调", () => {
  let clicked = 0;
  const template = menuTemplate(trayMenuModel({ connected: true, selected: "n1" }), {
    show: () => { clicked += 1; },
    disconnect: () => { clicked += 10; },
    quit: () => { clicked += 100; },
  });
  const separators = template.filter((item) => item.type === "separator");
  assert.equal(separators.length, 2);
  const statusItem = template.find((item) => item.label.includes("加速 ·"));
  assert.equal(statusItem.enabled, false, "状态行不可点");
  const disconnectItem = template.find((item) => item.label === "断开加速");
  assert.equal(typeof disconnectItem.click, "function");
  disconnectItem.click();
  assert.equal(clicked, 10, "点断开要调到 disconnect");
});

test("没有连接的菜单模板里不含断开的 click", () => {
  const template = menuTemplate(trayMenuModel({ connected: false }), {});
  assert.ok(!template.some((item) => item && item.label === "断开加速"));
});
