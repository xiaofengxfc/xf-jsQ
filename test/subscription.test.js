import test from "node:test";
import assert from "node:assert/strict";
import { parseSubscription } from "../src/subscription.js";

test("解析 Base64 节点列表", () => {
  const lines = [
    "trojan://pass@1.1.1.1:443?sni=example.com#Trojan%20A",
    "hysteria2://pass@2.2.2.2:443?sni=example.com#HY2%20B",
  ];
  const encoded = Buffer.from(lines.join("\n")).toString("base64");
  const result = parseSubscription(encoded);
  assert.equal(result.format, "uri");
  assert.equal(result.nodes.length, 2);
  assert.equal(result.nodes[0].name, "Trojan A");
  assert.equal(result.nodes[1].type, "hysteria2");
});

test("解析 Clash YAML 订阅", () => {
  const yaml = [
    "mixed-port: 7890",
    "proxies:",
    "  - name: Clash Trojan",
    "    type: trojan",
    "    server: 3.3.3.3",
    "    port: 443",
    "    password: pass",
    "    sni: example.com",
    "  - name: Clash SS",
    "    type: ss",
    "    server: 4.4.4.4",
    "    port: 8388",
    "    cipher: aes-256-gcm",
    "    password: pass",
  ].join("\n");
  const result = parseSubscription(yaml);
  assert.equal(result.format, "clash");
  assert.equal(result.nodes.length, 2);
  assert.equal(result.nodes[0].name, "Clash Trojan");
  assert.equal(result.nodes[1].type, "ss");
});

test("重名节点自动加后缀", () => {
  const lines = [
    "trojan://a@1.1.1.1:443#相同",
    "trojan://b@2.2.2.2:443#相同",
  ];
  const result = parseSubscription(Buffer.from(lines.join("\n")).toString("base64"));
  assert.deepEqual(result.nodes.map((node) => node.name), ["相同", "相同 #2"]);
});

test("跳过坏链接但保留好链接", () => {
  const lines = ["ftp://bad", "trojan://pass@1.1.1.1:443#Good"];
  const result = parseSubscription(Buffer.from(lines.join("\n")).toString("base64"));
  assert.equal(result.nodes.length, 1);
  assert.equal(result.errors.length, 1);
});
