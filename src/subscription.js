import YAML from "yaml";
import { ProtocolError, decodeBase64, filterClashProxies, parseNodeUri } from "./protocols.js";

function looksLikeClashYaml(text) {
  return /^\s*(proxies|proxy-groups|mixed-port|port|socks-port|proxy-providers)\s*:/m.test(text);
}

function uniqueName(seen, name) {
  const base = String(name || "未命名节点").trim() || "未命名节点";
  const count = seen.get(base) || 0;
  seen.set(base, count + 1);
  return count === 0 ? base : base + " #" + (count + 1);
}

export function parseSubscription(content, options = {}) {
  const text = String(content ?? "").trim();
  if (!text) throw new Error("订阅内容为空");
  const errors = [];
  let nodes = [];
  let format = "uri";

  if (looksLikeClashYaml(text)) {
    format = "clash";
    let document;
    try {
      document = YAML.parse(text);
    } catch (error) {
      throw new Error("Clash 订阅 YAML 解析失败: " + error.message);
    }
    if (!Array.isArray(document?.proxies) || document.proxies.length === 0) {
      throw new Error("Clash 订阅中没有可用的 proxies 节点");
    }
    // 先按 mihomo 的加载规则清洗：一条不认识的类型或无效 REALITY 公钥会让整份配置起不来。
    const filtered = filterClashProxies(document.proxies);
    nodes = filtered.nodes;
    for (const item of filtered.errors) errors.push({ line: item.name, message: item.message });
  } else {
    let payload = text;
    if (!payload.includes("://")) {
      try {
        payload = decodeBase64(payload);
      } catch (error) {
        throw new Error("订阅既不是 Clash YAML，也不是可解码的 Base64 节点列表");
      }
    }
    if (!payload.includes("://")) throw new Error("订阅中没有找到节点链接");
    const lines = payload.split(/\r?\n/).map((line) => line.trim()).filter(Boolean);
    lines.forEach((line, index) => {
      if (line.startsWith("#") || line.startsWith("//")) return;
      try {
        nodes.push(parseNodeUri(line, index));
      } catch (error) {
        errors.push({ line: line.slice(0, 120), message: error instanceof ProtocolError ? error.message : String(error) });
      }
    });
  }

  if (nodes.length === 0) {
    throw new Error("没有解析出任何节点" + (errors.length ? "（" + errors[0].message + "）" : ""));
  }

  const seen = new Map();
  nodes = nodes.map((node, index) => {
    const name = uniqueName(seen, node.name);
    return { ...node, id: "n" + (index + 1), name, proxy: { ...node.proxy, name } };
  });

  return { nodes, errors, format, source: options.sourceUrl || "", importedAt: new Date().toISOString() };
}

export async function fetchSubscription(url, options = {}) {
  let target;
  try {
    target = new URL(String(url).trim());
  } catch {
    throw new Error("订阅链接格式不正确");
  }
  if (!/^https?:$/.test(target.protocol)) throw new Error("订阅链接必须是 http 或 https");
  const response = await fetch(target, {
    headers: {
      "User-Agent": "mihomo/1.19.34",
      Accept: "*/*",
      ...(options.headers || {}),
    },
    redirect: "follow",
    signal: AbortSignal.timeout(options.timeout ?? 30000),
  });
  if (!response.ok) throw new Error("订阅下载失败: HTTP " + response.status);
  const content = await response.text();
  return parseSubscription(content, { sourceUrl: target.toString() });
}
