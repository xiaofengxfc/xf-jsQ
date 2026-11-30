import { Buffer } from "node:buffer";

export class ProtocolError extends Error {
  constructor(message, uri = "") {
    super(message);
    this.name = "ProtocolError";
    this.uri = uri;
  }
}

export function decodeBase64(input) {
  let value = String(input || "").trim().replace(/-/g, "+").replace(/_/g, "/");
  if (!value) throw new ProtocolError("空的 Base64 内容");
  if (/[^A-Za-z0-9+/=]/.test(value)) throw new ProtocolError("不是合法的 Base64");
  while (value.length % 4 !== 0) value += "=";
  return Buffer.from(value, "base64").toString("utf8");
}

function safeDecode(value) {
  try {
    return decodeURIComponent(String(value ?? ""));
  } catch {
    return String(value ?? "");
  }
}

export function parseQuery(query = "") {
  const out = {};
  for (const part of String(query).split("&")) {
    if (!part) continue;
    const index = part.indexOf("=");
    const key = index === -1 ? part : part.slice(0, index);
    const value = index === -1 ? "" : part.slice(index + 1);
    out[safeDecode(key).toLowerCase()] = safeDecode(value);
  }
  return out;
}

function splitHostPort(value) {
  let input = String(value || "").trim().replace(/^\/+|\/+$/g, "");
  let host = input;
  let port = "";
  if (input.startsWith("[")) {
    const end = input.indexOf("]");
    host = input.slice(1, end);
    port = input.slice(end + 1).replace(/^:/, "");
  } else {
    const index = input.lastIndexOf(":");
    if (index !== -1) {
      host = input.slice(0, index);
      port = input.slice(index + 1);
    }
  }
  const numeric = Number(port);
  if (!host || !Number.isFinite(numeric) || numeric <= 0) {
    throw new ProtocolError("节点地址或端口无效");
  }
  return { host, port: numeric };
}

function splitName(uri) {
  const hash = uri.indexOf("#");
  if (hash === -1) return { body: uri, name: "" };
  return { body: uri.slice(0, hash), name: safeDecode(uri.slice(hash + 1)).trim() };
}

function splitMainQuery(rest) {
  const index = rest.indexOf("?");
  if (index === -1) return { main: rest.replace(/\/+$/, ""), query: {} };
  return {
    main: rest.slice(0, index).replace(/\/+$/, ""),
    query: parseQuery(rest.slice(index + 1)),
  };
}

function splitCredentials(main) {
  const at = main.lastIndexOf("@");
  if (at === -1) throw new ProtocolError("节点缺少认证信息");
  return { credentials: main.slice(0, at), address: main.slice(at + 1) };
}

function wsOptions(query, defaultPath = "/") {
  const opts = { path: query.path || defaultPath };
  const host = query.host || query["ws-host"] || "";
  if (host) opts.headers = { Host: host };
  return opts;
}

function tlsOptions(proxy, query, fallbackHost, field = "servername") {
  proxy.tls = true;
  proxy[field] = query.sni || query.host || fallbackHost;
  if (query.allowinsecure === "1" || query.insecure === "1" || query.allow_insecure === "1") {
    proxy["skip-cert-verify"] = true;
  }
  if (query.fp) proxy["client-fingerprint"] = query.fp;
  if (query.alpn) {
    proxy.alpn = query.alpn.split(",").map((item) => item.trim()).filter(Boolean);
  }
}

function applyTransport(proxy, query, network) {
  if (network === "ws") {
    proxy.network = "ws";
    proxy["ws-opts"] = wsOptions(query);
  } else if (network === "grpc") {
    proxy.network = "grpc";
    proxy["grpc-opts"] = { "grpc-service-name": query.servicename || query["service-name"] || "" };
  } else if (network === "http" || network === "h2") {
    proxy.network = "http";
    proxy["http-opts"] = {
      method: "GET",
      path: [query.path || "/"],
      headers: query.host ? { Host: [query.host] } : undefined,
    };
  } else if (network && network !== "tcp") {
    proxy.network = network;
  }
}

function parseVless(uri, name) {
  const { main, query } = splitMainQuery(uri.slice("vless://".length));
  const { credentials, address } = splitCredentials(main);
  const uuid = safeDecode(credentials).replace(/^\/+/, "");
  const { host, port } = splitHostPort(address);
  if (!uuid) throw new ProtocolError("VLESS 缺少 UUID");
  const network = (query.type || "tcp").toLowerCase();
  const security = (query.security || "none").toLowerCase();
  const proxy = { name, type: "vless", server: host, port, uuid, udp: true };
  if (query.flow) proxy.flow = query.flow;
  if (security === "tls" || security === "reality" || security === "xtls") tlsOptions(proxy, query, host);
  if (security === "reality") {
    proxy["reality-opts"] = { "public-key": query.pbk || "", "short-id": query.sid || "" };
  }
  applyTransport(proxy, query, network);
  return { type: "vless", server: host, port, proxy };
}

function parseVmess(uri, name) {
  const { main } = splitMainQuery(uri.slice("vmess://".length));
  const encoded = main.split(":")[0];
  let data;
  try {
    data = JSON.parse(decodeBase64(encoded));
  } catch {
    throw new ProtocolError("VMess 链接不是合法的 Base64 JSON");
  }
  const host = String(data.add || "").trim();
  const port = Number(data.port);
  if (!host || !port || !data.id) throw new ProtocolError("VMess 缺少服务器地址、端口或 UUID");
  const network = String(data.net || "tcp").toLowerCase();
  const proxy = {
    name,
    type: "vmess",
    server: host,
    port,
    uuid: String(data.id),
    alterId: Number(data.aid || 0),
    cipher: data.scy || "auto",
    udp: true,
  };
  if (String(data.tls || "").toLowerCase() === "tls" || data.tls === true) {
    proxy.tls = true;
    proxy.servername = data.sni || data.host || host;
    proxy["skip-cert-verify"] = true;
  }
  if (network === "ws") {
    proxy.network = "ws";
    proxy["ws-opts"] = {
      path: data.path || "/",
      headers: data.host ? { Host: data.host } : undefined,
    };
  } else if (network === "grpc") {
    proxy.network = "grpc";
    proxy["grpc-opts"] = { "grpc-service-name": data.path || "" };
  } else if (network && network !== "tcp") {
    proxy.network = network;
  }
  return { type: "vmess", server: host, port, proxy, defaultName: String(data.ps || "").trim() };
}

function parseTrojan(uri, name) {
  const { main, query } = splitMainQuery(uri.slice("trojan://".length));
  const { credentials, address } = splitCredentials(main);
  const password = safeDecode(credentials);
  const { host, port } = splitHostPort(address);
  const proxy = { name, type: "trojan", server: host, port, password, udp: true };
  tlsOptions(proxy, query, host, "sni");
  applyTransport(proxy, query, (query.type || "tcp").toLowerCase());
  return { type: "trojan", server: host, port, proxy };
}

function parseHysteria2(uri, name) {
  const scheme = uri.slice(0, uri.indexOf("://") + 3);
  const { main, query } = splitMainQuery(uri.slice(scheme.length));
  const { credentials, address } = splitCredentials(main);
  const password = safeDecode(credentials);
  const { host, port } = splitHostPort(address);
  const proxy = { name, type: "hysteria2", server: host, port, password, udp: true };
  if (query.sni) proxy.sni = query.sni;
  if (query.insecure === "1" || query.allowinsecure === "1") proxy["skip-cert-verify"] = true;
  if (query.obfs) {
    proxy.obfs = query.obfs;
    if (query["obfs-password"]) proxy["obfs-password"] = query["obfs-password"];
  }
  if (query.pinsha256) proxy.fingerprint = query.pinsha256;
  if (query.up) proxy.up = Number(query.up) || query.up;
  if (query.down) proxy.down = Number(query.down) || query.down;
  return { type: "hysteria2", server: host, port, proxy };
}

function parseShadowsocks(uri, name) {
  const rest = uri.slice("ss://".length);
  const { main, query } = splitMainQuery(rest);
  let credentialsText;
  let address;
  if (main.includes("@")) {
    const parts = splitCredentials(main);
    credentialsText = parts.credentials.includes(":")
      ? safeDecode(parts.credentials)
      : decodeBase64(parts.credentials);
    address = parts.address;
  } else {
    const decoded = decodeBase64(main);
    const parts = splitCredentials(decoded);
    credentialsText = parts.credentials;
    address = parts.address;
  }
  const colon = credentialsText.indexOf(":");
  if (colon === -1) throw new ProtocolError("Shadowsocks 缺少加密方式或密码");
  const method = credentialsText.slice(0, colon).trim();
  const password = credentialsText.slice(colon + 1);
  const { host, port } = splitHostPort(address);
  const proxy = { name, type: "ss", server: host, port, cipher: method, password, udp: true };
  const plugin = query.plugin || "";
  if (plugin.startsWith("obfs-local") || plugin.startsWith("simple-obfs")) {
    const opts = parseQuery(plugin.split(";").slice(1).join("&"));
    proxy.plugin = "obfs";
    proxy["plugin-opts"] = { mode: opts.obfs || "http", host: opts["obfs-host"] || "" };
  } else if (plugin.startsWith("v2ray-plugin")) {
    const opts = parseQuery(plugin.split(";").slice(1).join("&"));
    proxy.plugin = "v2ray-plugin";
    proxy["plugin-opts"] = { mode: "websocket", host: opts.host || "", path: opts.path || "/", tls: opts.tls === "true" };
  }
  return { type: "ss", server: host, port, proxy };
}

function parseShadowsocksR(uri, name) {
  const decoded = decodeBase64(uri.slice("ssr://".length));
  const [main, queryString = ""] = decoded.split("/?");
  const fields = main.split(":");
  if (fields.length < 6) throw new ProtocolError("SSR 链接字段不完整");
  const password = decodeBase64(fields[5]);
  const query = parseQuery(queryString);
  const proxy = {
    name,
    type: "ssr",
    server: fields[0],
    port: Number(fields[1]),
    protocol: fields[2],
    cipher: fields[3],
    obfs: fields[4],
    password,
  };
  if (query.protocolparam) proxy["protocol-param"] = safeDecode(decodeBase64(query.protocolparam));
  if (query.obfsparam) proxy["obfs-param"] = safeDecode(decodeBase64(query.obfsparam));
  return { type: "ssr", server: fields[0], port: Number(fields[1]), proxy };
}

function parseTuic(uri, name) {
  const { main, query } = splitMainQuery(uri.slice("tuic://".length));
  const { credentials, address } = splitCredentials(main);
  const colon = credentials.indexOf(":");
  if (colon === -1) throw new ProtocolError("TUIC 缺少 UUID 或密码");
  const uuid = safeDecode(credentials.slice(0, colon));
  const password = safeDecode(credentials.slice(colon + 1));
  const { host, port } = splitHostPort(address);
  const proxy = {
    name,
    type: "tuic",
    server: host,
    port,
    uuid,
    password,
    "udp-relay-mode": "native",
    "congestion-controller": query.congestion_control || query.congestion || "bbr",
  };
  if (query.sni) proxy.sni = query.sni;
  if (query.allowinsecure === "1" || query.insecure === "1") proxy["skip-cert-verify"] = true;
  if (query.alpn) proxy.alpn = query.alpn.split(",").map((item) => item.trim()).filter(Boolean);
  return { type: "tuic", server: host, port, proxy };
}

function parseSocks(uri, name) {
  const scheme = uri.slice(0, uri.indexOf("://")).toLowerCase();
  const { main } = splitMainQuery(uri.slice(scheme.length + 3));
  const at = main.lastIndexOf("@");
  let username;
  let password;
  let address = main;
  if (at !== -1) {
    const userinfo = main.slice(0, at);
    const colon = userinfo.indexOf(":");
    username = safeDecode(colon === -1 ? userinfo : userinfo.slice(0, colon));
    password = colon === -1 ? "" : safeDecode(userinfo.slice(colon + 1));
    address = main.slice(at + 1);
  }
  const { host, port } = splitHostPort(address);
  const type = scheme === "socks" ? "socks5" : scheme === "https" ? "http" : scheme;
  const proxy = { name, type, server: host, port, udp: type === "socks5" };
  if (username) proxy.username = username;
  if (password) proxy.password = password;
  return { type: proxy.type, server: host, port, proxy };
}

const PARSERS = {
  vless: parseVless,
  vmess: parseVmess,
  trojan: parseTrojan,
  hysteria2: parseHysteria2,
  hy2: parseHysteria2,
  ss: parseShadowsocks,
  ssr: parseShadowsocksR,
  tuic: parseTuic,
  socks5: parseSocks,
  socks: parseSocks,
  http: parseSocks,
  // mihomo 没有 "https" 这个代理类型，写成 https 会让整份配置加载失败；HTTPS 代理按 http 处理。
  https: parseSocks,
};

export const SUPPORTED_PROTOCOLS = Object.keys(PARSERS);

// mihomo 认的代理类型。配置里只要混进一个不认识的类型，mihomo 会整份配置校验失败，
// 表现就是"所有协议忽然都不能用"，所以入库前必须逐条过滤，并给出可读的原因。
const MIHOMO_PROXY_TYPES = new Set([
  "ss", "ssr", "vmess", "vless", "trojan", "hysteria", "hysteria2", "tuic",
  "socks5", "http", "wireguard", "snell", "anytls", "ssh",
]);

function b64ByteLength(value) {
  const clean = String(value || "").replace(/=+$/, "").replace(/-/g, "+").replace(/_/g, "/");
  return Math.floor((clean.length * 3) / 4);
}

/**
 * 校验并清洗一条代理配置。返回 { proxy } 或 { error }。
 * 校验依据是 mihomo 自身的加载规则，宁可丢弃单个坏节点，也不能让整份配置起不来。
 */
export function sanitizeProxy(proxy) {
  if (!proxy || typeof proxy !== "object") return { error: "节点配置为空" };
  let type = String(proxy.type || "").trim().toLowerCase();
  // Clash 订阅里偶尔出现 "https" 类型，mihomo 没有这个名字，按 http + TLS 处理。
  const fromHttps = type === "https";
  if (fromHttps) type = "http";
  if (!MIHOMO_PROXY_TYPES.has(type)) return { error: "不支持的协议类型: " + (type || "未知") };
  if (!proxy.server) return { error: "缺少服务器地址" };
  if (!Number.isFinite(Number(proxy.port)) || Number(proxy.port) <= 0) return { error: "端口无效" };
  const out = { ...proxy, type };
  if (fromHttps) out.tls = true;

  if (type === "vless" && out["reality-opts"]) {
    const opts = out["reality-opts"] || {};
    const publicKey = String(opts["public-key"] || "").trim();
    // REALITY 公钥必须是 32 字节的 base64url，长度不对时 mihomo 会直接拒绝整份配置。
    if (b64ByteLength(publicKey) !== 32) return { error: "REALITY public-key 无效（需要 32 字节 base64）" };
    out["reality-opts"] = { ...opts, "public-key": publicKey };
    if (!out.flow) out.flow = "xtls-rprx-vision";
    out.tls = true;
  }
  if (out["ws-opts"]?.path && !String(out["ws-opts"].path).startsWith("/")) {
    out["ws-opts"] = { ...out["ws-opts"], path: "/" + out["ws-opts"].path };
  }
  if (out.alpn && !Array.isArray(out.alpn)) {
    out.alpn = String(out.alpn).split(",").map((item) => item.trim()).filter(Boolean);
  }
  return { proxy: out };
}

export function parseNodeUri(uri, index = 0) {
  const trimmed = String(uri || "").trim();
  const schemeEnd = trimmed.indexOf("://");
  if (schemeEnd === -1) throw new ProtocolError("不是合法的节点链接", trimmed);
  const scheme = trimmed.slice(0, schemeEnd).toLowerCase();
  const parser = PARSERS[scheme];
  if (!parser) throw new ProtocolError("不支持的协议: " + scheme, trimmed);
  const { body, name } = splitName(trimmed);
  const parsed = parser(body, name);
  const displayName = (name || "").trim() || (parsed.defaultName || "").trim() || (parsed.type + "-" + parsed.server + ":" + parsed.port);
  const checked = sanitizeProxy({ ...parsed.proxy, name: displayName });
  if (checked.error) throw new ProtocolError(checked.error + "（" + displayName + "）", trimmed);
  return {
    id: "n" + (index + 1),
    name: displayName,
    type: checked.proxy.type,
    server: parsed.server,
    port: Number(parsed.port),
    uri: trimmed,
    origin: "uri",
    proxy: checked.proxy,
  };
}

export function proxyFromClash(proxy, index = 0) {
  const name = String(proxy.name || proxy.type + "-" + proxy.server + "-" + index);
  return {
    id: "n" + (index + 1),
    name,
    type: String(proxy.type || "unknown"),
    server: String(proxy.server || ""),
    port: Number(proxy.port || 0),
    uri: null,
    origin: "clash",
    proxy: { ...proxy, name },
  };
}

/**
 * 从 Clash 订阅里筛出能用的节点：保留顺序、跳过核不认识的条目并记录原因，
 * 避免一个坏节点拖垮整份订阅。
 */
export function filterClashProxies(proxies, startIndex = 0) {
  const nodes = [];
  const errors = [];
  for (const proxy of proxies) {
    if (!proxy || !proxy.name || !proxy.type || !proxy.server) continue;
    const checked = sanitizeProxy(proxy);
    if (checked.error) {
      errors.push({ name: String(proxy.name), message: checked.error });
      continue;
    }
    nodes.push(proxyFromClash(checked.proxy, startIndex + nodes.length));
  }
  return { nodes, errors };
}
