import test from "node:test";
import assert from "node:assert/strict";
import { filterClashProxies, parseNodeUri, sanitizeProxy } from "../src/protocols.js";

test("解析 Hysteria2 节点", () => {
  const node = parseNodeUri("hysteria2://pass123@1.2.3.4:443?sni=example.com&insecure=1&obfs=salamander&obfs-password=abc&up=50&down=200#HY2%20Test");
  assert.equal(node.type, "hysteria2");
  assert.equal(node.server, "1.2.3.4");
  assert.equal(node.port, 443);
  assert.equal(node.name, "HY2 Test");
  assert.equal(node.proxy.password, "pass123");
  assert.equal(node.proxy.sni, "example.com");
  assert.equal(node.proxy["skip-cert-verify"], true);
  assert.equal(node.proxy.obfs, "salamander");
  assert.equal(node.proxy["obfs-password"], "abc");
});

test("解析 VLESS WS TLS 节点", () => {
  const node = parseNodeUri("vless://uuid-1234@5.6.7.8:443?security=tls&type=ws&host=cdn.example.com&path=%2Fws&sni=cdn.example.com&fp=chrome#VLESS%20Test");
  assert.equal(node.type, "vless");
  assert.equal(node.proxy.uuid, "uuid-1234");
  assert.equal(node.proxy.network, "ws");
  assert.equal(node.proxy["ws-opts"].path, "/ws");
  assert.equal(node.proxy["ws-opts"].headers.Host, "cdn.example.com");
  assert.equal(node.proxy.servername, "cdn.example.com");
  assert.equal(node.proxy["client-fingerprint"], "chrome");
});

test("解析 VMess WS 节点", () => {
  const payload = Buffer.from(JSON.stringify({ v: "2", ps: "VMess Test", add: "6.7.8.9", port: 8080, id: "vmess-uuid", aid: 0, scy: "auto", net: "ws", type: "none", host: "vm.example.com", path: "/vm", tls: "tls" })).toString("base64");
  const node = parseNodeUri("vmess://" + payload);
  assert.equal(node.type, "vmess");
  assert.equal(node.server, "6.7.8.9");
  assert.equal(node.port, 8080);
  assert.equal(node.proxy.uuid, "vmess-uuid");
  assert.equal(node.proxy.network, "ws");
  assert.equal(node.proxy["ws-opts"].path, "/vm");
  assert.equal(node.proxy.tls, true);
  assert.equal(node.name, "VMess Test");
});

test("解析 Shadowsocks 节点", () => {
  const credentials = Buffer.from("aes-256-gcm:password").toString("base64");
  const node = parseNodeUri("ss://" + credentials + "@9.9.9.9:8388#SS%20Test");
  assert.equal(node.type, "ss");
  assert.equal(node.proxy.cipher, "aes-256-gcm");
  assert.equal(node.proxy.password, "password");
  assert.equal(node.port, 8388);
});

test("解析 Trojan 节点", () => {
  const node = parseNodeUri("trojan://secret@1.1.1.1:443?sni=example.com#Trojan");
  assert.equal(node.type, "trojan");
  assert.equal(node.proxy.password, "secret");
  assert.equal(node.proxy.sni, "example.com");
});

test("解析 TUIC 节点", () => {
  const node = parseNodeUri("tuic://uuid-1:pass-1@2.2.2.2:443?sni=example.com&congestion_control=bbr&alpn=h3#TUIC");
  assert.equal(node.type, "tuic");
  assert.equal(node.proxy.uuid, "uuid-1");
  assert.equal(node.proxy.password, "pass-1");
  assert.equal(node.proxy["congestion-controller"], "bbr");
});

test("拒绝未知协议", () => {
  assert.throws(() => parseNodeUri("ftp://1.2.3.4:21#x"), /不支持的协议/);
});

test("https 代理链接按 http 类型输出，内核才认", () => {
  const node = parseNodeUri("https://user:pass@1.2.3.4:8443#HTTPS 代理");
  assert.equal(node.type, "http");
  assert.equal(node.proxy.type, "http");
});

test("无效 REALITY 公钥在解析阶段就被拒绝，不会拖垮整份配置", () => {
  assert.throws(
    () => parseNodeUri("vless://uuid@1.2.3.4:443?security=reality&pbk=abc&sid=1234&type=tcp#reality"),
    /REALITY public-key 无效/
  );
});

test("合法 REALITY 公钥保留并补上 xtls-rprx-vision", () => {
  const key = Buffer.alloc(32, 7).toString("base64url");
  const node = parseNodeUri("vless://uuid@1.2.3.4:443?security=reality&pbk=" + key + "&sid=1234&type=tcp#reality");
  assert.equal(node.proxy["reality-opts"]["public-key"], key);
  assert.equal(node.proxy.flow, "xtls-rprx-vision");
});

test("清洗代理时丢弃内核不认识的类型", () => {
  const bad = sanitizeProxy({ name: "x", type: "https", server: "1.2.3.4", port: 443 });
  assert.equal(bad.error, undefined);
  assert.equal(bad.proxy.type, "http");
  const unknown = sanitizeProxy({ name: "y", type: "quic", server: "1.2.3.4", port: 443 });
  assert.match(unknown.error, /不支持的协议类型/);
});

test("Clash 订阅里混入坏节点只跳过该条，其余照常导入", () => {
  const { nodes, errors } = filterClashProxies([
    { name: "好节点", type: "vless", server: "1.2.3.4", port: 443, uuid: "u" },
    { name: "坏 REALITY", type: "vless", server: "1.2.3.5", port: 443, uuid: "u", "reality-opts": { "public-key": "abc" } },
    { name: "未知类型", type: "quic", server: "1.2.3.6", port: 443 },
  ]);
  assert.equal(nodes.length, 1);
  assert.equal(nodes[0].name, "好节点");
  assert.equal(errors.length, 2);
});
