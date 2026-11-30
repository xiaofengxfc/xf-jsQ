import test from "node:test";
import assert from "node:assert/strict";
import { buildMihomoConfig, renderMihomoConfig } from "../src/config.js";

const nodes = [
  { name: "A", type: "trojan", server: "1.1.1.1", port: 443, proxy: { name: "A", type: "trojan", server: "1.1.1.1", port: 443, password: "x" } },
  { name: "B", type: "hysteria2", server: "2.2.2.2", port: 443, proxy: { name: "B", type: "hysteria2", server: "2.2.2.2", port: 443, password: "y" } },
];

test("系统代理模式关闭 TUN", () => {
  const config = buildMihomoConfig({ nodes, mode: "system", settings: { secret: "s" } });
  assert.equal(config.tun.enable, false);
  assert.equal(config["proxy-groups"][0].name, "AUTO");
  assert.equal(config["proxy-groups"][0].type, "url-test");
  assert.deepEqual(config["proxy-groups"][0].proxies, ["A", "B"]);
  assert.equal(config.rules.at(-1), "MATCH,GAME");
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
test("TUN 模式按游戏进程分流，其余非国内流量走加速", () => {
  const profile = { id: "steam", name: "Steam", processes: ["steam.exe", "steamwebhelper.exe"], domains: ["steampowered.com"] };
  const config = buildMihomoConfig({ nodes, mode: "tun", settings: { profile, secret: "s" } });
  assert.ok(config.rules.includes("PROCESS-NAME,steam.exe,GAME"));
  assert.ok(config.rules.includes("DOMAIN-SUFFIX,steampowered.com,GAME"));
  // TUN 接管整机流量，国内仍然直连，境外走加速，否则会出现"连上但打不开网站"。
  assert.ok(config.rules.includes("GEOIP,CN,DIRECT"));
  assert.equal(config.rules.at(-1), "MATCH,GAME");
});

test("系统代理模式不再用 MATCH,DIRECT 把浏览器直连打死", () => {
  const profile = { id: "steam", name: "Steam", processes: ["steam.exe", "steamwebhelper.exe"], domains: ["steampowered.com"] };
  const config = buildMihomoConfig({ nodes, mode: "system", settings: { profile, secret: "s" } });
  // 系统代理只会收到主动读代理的程序（浏览器/商店），直连它们等于所有网页都打不开。
  assert.equal(config.rules.at(-1), "MATCH,GAME");
  assert.ok(config.rules.includes("PROCESS-NAME,steam.exe,GAME"));
  assert.ok(!config.rules.includes("MATCH,DIRECT"));
});

test("系统代理模式仍然放行私网与国内站点", () => {
  const config = buildMihomoConfig({ nodes, mode: "system", settings: { secret: "s" } });
  assert.ok(config.rules.includes("IP-CIDR,192.168.0.0/16,DIRECT,no-resolve"));
  assert.ok(config.rules.includes("DOMAIN-SUFFIX,cn,DIRECT"));
  assert.ok(config.rules.includes("GEOIP,CN,DIRECT"));
});

test("全局代理模式不再按国内分流", () => {
  const config = buildMihomoConfig({ nodes, mode: "tun", settings: { globalProxy: true, secret: "s" } });
  assert.equal(config.rules.at(-1), "MATCH,GAME");
  assert.ok(!config.rules.some((rule) => rule === "GEOIP,CN,DIRECT"));
});

test("单个游戏按进程分流且不串到 Steam 域名", () => {
  const profile = { id: "cs2", name: "CS2", processes: ["cs2.exe"], domains: [] };
  const config = buildMihomoConfig({ nodes, mode: "tun", settings: { profile, secret: "s" } });
  assert.ok(config.rules.includes("PROCESS-NAME,cs2.exe,GAME"));
  assert.ok(!config.rules.some((rule) => rule.startsWith("DOMAIN-SUFFIX,steampowered")));
  assert.equal(config.rules.at(-1), "MATCH,GAME");
});
