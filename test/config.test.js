import test from "node:test";
import assert from "node:assert/strict";
import { buildMihomoConfig, renderMihomoConfig } from "../src/config.js";

const nodes = [
  { name: "A", type: "trojan", server: "1.1.1.1", port: 443, proxy: { name: "A", type: "trojan", server: "1.1.1.1", port: 443, password: "x" } },
  { name: "B", type: "hysteria2", server: "2.2.2.2", port: 443, proxy: { name: "B", type: "hysteria2", server: "2.2.2.2", port: 443, password: "y" } },
];

const steamProfile = { id: "steam", name: "Steam", processes: ["steam.exe", "steamwebhelper.exe"], domains: ["steampowered.com"] };

test("系统代理模式关闭 TUN", () => {
  const config = buildMihomoConfig({ nodes, mode: "system", settings: { secret: "s" } });
  assert.equal(config.tun.enable, false);
  assert.equal(config["proxy-groups"][0].name, "AUTO");
  assert.equal(config["proxy-groups"][0].type, "url-test");
  assert.deepEqual(config["proxy-groups"][0].proxies, ["A", "B"]);
  // 没有游戏、也不是全局代理时没有任何流量该进代理。
  assert.equal(config.rules.at(-1), "MATCH,DIRECT");
});

test("TUN 模式开启虚拟网卡和 fake-ip", () => {
  const config = buildMihomoConfig({ nodes, mode: "tun", settings: { secret: "s", gameProcesses: ["game.exe"] } });
  assert.equal(config.tun.enable, true);
  assert.equal(config.dns["enhanced-mode"], "fake-ip");
  assert.ok(config.rules.includes("PROCESS-NAME,game.exe,GAME"));
});

test("生成的 YAML 可包含中文与 emoji 节点名", () => {
  const text = renderMihomoConfig({ nodes: [{ ...nodes[0], name: "🇭🇰 香港节点" }], mode: "system", settings: {} });
  assert.match(text, /香港节点/);
});

test("游戏页加速只放行该游戏的进程与域名，其余直连", () => {
  const config = buildMihomoConfig({ nodes, mode: "tun", settings: { profile: steamProfile, secret: "s" } });
  assert.ok(config.rules.includes("PROCESS-NAME,steam.exe,GAME"));
  assert.ok(config.rules.includes("PROCESS-NAME,steamwebhelper.exe,GAME"));
  assert.ok(config.rules.includes("DOMAIN-SUFFIX,steampowered.com,GAME"));
  // TUN 接管整机流量，非游戏流量必须显式直连，否则等于整机加速。
  assert.equal(config.rules.at(-1), "MATCH,DIRECT");
  assert.ok(!config.rules.includes("MATCH,GAME"));
});

test("系统代理模式也只加速游戏，浏览器等其它程序直连", () => {
  const config = buildMihomoConfig({ nodes, mode: "system", settings: { profile: steamProfile, secret: "s" } });
  assert.ok(config.rules.includes("PROCESS-NAME,steam.exe,GAME"));
  assert.equal(config.rules.at(-1), "MATCH,DIRECT");
});

test("游戏模式仍然放行私网", () => {
  const config = buildMihomoConfig({ nodes, mode: "tun", settings: { profile: steamProfile, secret: "s" } });
  const lastPrivate = config.rules.findIndex((rule) => rule === "IP-CIDR,192.168.0.0/16,DIRECT,no-resolve");
  const firstGame = config.rules.findIndex((rule) => rule.startsWith("PROCESS-NAME,"));
  assert.ok(lastPrivate >= 0, "缺私网直连规则");
  // 私网规则必须排在进程规则之前，否则局域网联机流量会被卷进代理。
  assert.ok(lastPrivate < firstGame, "私网规则应早于游戏进程规则");
});

test("全局代理模式（代理页）一切走代理且不按国内分流", () => {
  const config = buildMihomoConfig({ nodes, mode: "tun", settings: { globalProxy: true, secret: "s" } });
  assert.equal(config.rules.at(-1), "MATCH,GAME");
  assert.ok(!config.rules.includes("MATCH,DIRECT"));
  assert.ok(!config.rules.some((rule) => rule === "GEOIP,CN,DIRECT"));
});

test("单个游戏按进程分流且不串到 Steam 域名", () => {
  const profile = { id: "cs2", name: "CS2", processes: ["cs2.exe"], domains: [] };
  const config = buildMihomoConfig({ nodes, mode: "tun", settings: { profile, secret: "s" } });
  assert.ok(config.rules.includes("PROCESS-NAME,cs2.exe,GAME"));
  assert.ok(!config.rules.some((rule) => rule.startsWith("DOMAIN-SUFFIX,steampowered")));
  assert.equal(config.rules.at(-1), "MATCH,DIRECT");
});

test("同一份设置下，全局与游戏配置只有兜底规则不同", () => {
  const game = buildMihomoConfig({ nodes, mode: "system", settings: { profile: steamProfile, secret: "s" } });
  const global = buildMihomoConfig({ nodes, mode: "system", settings: { profile: steamProfile, globalProxy: true, secret: "s" } });
  assert.equal(game.rules.at(-1), "MATCH,DIRECT");
  assert.equal(global.rules.at(-1), "MATCH,GAME");
  assert.ok(global.rules.length < game.rules.length);
});
