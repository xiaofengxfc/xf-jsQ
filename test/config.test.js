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
test("Steam 模式只分流 Steam，其他流量直连", () => {
  const profile = { id: "steam", name: "Steam", processes: ["steam.exe", "steamwebhelper.exe"], domains: ["steampowered.com"] };
  const config = buildMihomoConfig({ nodes, mode: "tun", settings: { profile, secret: "s" } });
  assert.equal(config.rules.at(-1), "MATCH,DIRECT");
  assert.ok(config.rules.includes("PROCESS-NAME,steam.exe,GAME"));
  assert.ok(config.rules.includes("DOMAIN-SUFFIX,steampowered.com,GAME"));
  assert.ok(!config.rules.some((rule) => rule === "GEOIP,CN,DIRECT"));
});

test("全局代理模式不再按国内分流", () => {
  const config = buildMihomoConfig({ nodes, mode: "tun", settings: { globalProxy: true, secret: "s" } });
  assert.equal(config.rules.at(-1), "MATCH,GAME");
  assert.ok(!config.rules.some((rule) => rule === "GEOIP,CN,DIRECT"));
});

test("单个游戏只按进程分流", () => {
  const profile = { id: "cs2", name: "CS2", processes: ["cs2.exe"], domains: [] };
  const config = buildMihomoConfig({ nodes, mode: "tun", settings: { profile, secret: "s" } });
  assert.equal(config.rules.at(-1), "MATCH,DIRECT");
  assert.ok(config.rules.includes("PROCESS-NAME,cs2.exe,GAME"));
  assert.ok(!config.rules.some((rule) => rule.startsWith("DOMAIN-SUFFIX,steampowered")));
});
