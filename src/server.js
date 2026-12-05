import http from "node:http";
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT_DIR = path.join(path.dirname(fileURLToPath(import.meta.url)), "..");
const PUBLIC_DIR = path.join(ROOT_DIR, "public");
// shared/ 是两端共用的浏览器模块，手机端用的是它的构建副本。
const SHARED_DIR = path.join(ROOT_DIR, "shared");

const MIME = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".json": "application/json; charset=utf-8",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".jpg": "image/jpeg",
  ".jpeg": "image/jpeg",
  ".webp": "image/webp",
  ".ico": "image/x-icon",
};

// 只监听本机不等于安全：浏览器里任意网页都能往 127.0.0.1 发请求（CSRF），
// DNS rebinding 还能让攻击者域名解析到本机后读到 /api/status。两道闸：
// 1) Host 必须是 IP 字面量或 localhost——rebinding 请求带的永远是攻击者域名；
// 2) 带了 Origin 的请求，来源必须和 Host 同源（或本机）。
function isLoopbackName(hostname) {
  return hostname === "localhost" || hostname === "127.0.0.1" || hostname === "::1" || hostname === "[::1]";
}

function isIpLiteral(hostname) {
  return /^\d{1,3}(\.\d{1,3}){3}$/.test(hostname) || hostname.includes(":") || /^\[[0-9a-f:]+\]$/i.test(hostname);
}

export function rejectForeignRequest(request) {
  const hostname = String(request.headers.host || "").replace(/:\d+$/, "").toLowerCase();
  if (!hostname || (!isIpLiteral(hostname) && !isLoopbackName(hostname))) return "Host 不被允许";
  const origin = request.headers.origin;
  if (!origin) return null;
  let parsed;
  try { parsed = new URL(origin); } catch { return "Origin 不被允许"; }
  const originHost = parsed.hostname.toLowerCase();
  return originHost === hostname || isLoopbackName(originHost) ? null : "Origin 不被允许";
}

async function readBody(request) {
  const chunks = [];
  let size = 0;
  for await (const chunk of request) {
    size += chunk.length;
    if (size > 2 * 1024 * 1024) throw new Error("请求体过大");
    chunks.push(chunk);
  }
  if (!chunks.length) return {};
  const text = Buffer.concat(chunks).toString("utf8");
  try { return JSON.parse(text); } catch { throw new Error("请求体不是合法 JSON"); }
}

function sendJson(response, status, payload) {
  const body = JSON.stringify(payload);
  response.writeHead(status, {
    "Content-Type": "application/json; charset=utf-8",
    "Cache-Control": "no-store",
    "Content-Length": Buffer.byteLength(body),
  });
  response.end(body);
}

// 页面外壳（HTML）随版本变化，必须每次回源；脚本、样式、封面这类资源带内容指纹，
// 用 ETag 协商，命中 304 就不用再传一遍（以前全部 no-store，每开一次窗口都重下几百张图）。
const CACHEABLE = new Set([".js", ".css", ".svg", ".png", ".jpg", ".jpeg", ".webp", ".ico"]);

function serveStatic(request, response, pathname) {
  const shared = pathname.startsWith("/shared/");
  const baseDir = shared ? SHARED_DIR : PUBLIC_DIR;
  const relative = shared
    ? pathname.slice("/shared/".length)
    : pathname === "/" ? "index.html" : pathname === "/settings" || pathname === "/settings/" ? "settings.html" : pathname === "/proxy" || pathname === "/proxy/" ? "proxy.html" : pathname === "/update" || pathname === "/update/" ? "update.html" : pathname.replace(/^\/+/, "");
  const filePath = path.resolve(baseDir, relative);
  if (!filePath.startsWith(baseDir + path.sep)) {
    response.writeHead(403);
    response.end("Forbidden");
    return;
  }
  fs.readFile(filePath, (error, data) => {
    if (error) {
      response.writeHead(404, { "Content-Type": "text/plain; charset=utf-8" });
      response.end("Not found");
      return;
    }
    const ext = path.extname(filePath).toLowerCase();
    const etag = "\"" + crypto.createHash("sha1").update(data).digest("hex").slice(0, 16) + "\"";
    const cacheable = CACHEABLE.has(ext);
    if (cacheable && (request?.headers?.["if-none-match"] || "") === etag) {
      response.writeHead(304, { ETag: etag, "Cache-Control": "no-cache" });
      response.end();
      return;
    }
    const headers = {
      "Content-Type": MIME[ext] || "application/octet-stream",
      "Cache-Control": cacheable ? "no-cache" : "no-store",
      "Content-Length": data.length,
    };
    if (cacheable) headers.ETag = etag;
    response.writeHead(200, headers);
    response.end(data);
  });
}

export function createServer(app) {
  return http.createServer(async (request, response) => {
    const url = new URL(request.url, "http://127.0.0.1");
    const pathname = url.pathname;
    if (!pathname.startsWith("/api/")) {
      serveStatic(request, response, pathname);
      return;
    }
    const blocked = rejectForeignRequest(request);
    if (blocked) {
      sendJson(response, 403, { ok: false, error: blocked });
      return;
    }
    try {
      if (request.method === "GET" && pathname === "/api/status") {
        // ?compact=1：只回界面高频轮询需要的字段（节点列表压成 name+latency）。
        const compact = url.searchParams.get("compact") === "1";
        return sendJson(response, 200, { ok: true, data: app.status({ compact }) });
      }
      if (request.method === "GET" && pathname === "/api/logs") {
        return sendJson(response, 200, { ok: true, data: app.logs(Number(url.searchParams.get("limit")) || 300) });
      }
      if (request.method === "GET" && pathname === "/api/config") {
        // 先把 YAML 生成出来再写响应头：还没导入订阅时 configPreview 会抛错，
        // 先写 200 头再进 catch 就会二次写头，ERR_HTTP_HEADERS_SENT 直接把进程带走。
        const yaml = app.configPreview();
        response.writeHead(200, { "Content-Type": "text/yaml; charset=utf-8", "Cache-Control": "no-store" });
        return response.end(yaml);
      }
      if (request.method === "GET" && pathname === "/api/subscriptions") {
        return sendJson(response, 200, { ok: true, data: app.subscriptionsInfo() });
      }
      if (request.method === "POST" && pathname === "/api/subscriptions/remove") {
        const body = await readBody(request);
        return sendJson(response, 200, { ok: true, data: await app.removeSubscription(body.id) });
      }
      if (request.method === "POST" && pathname === "/api/subscriptions/refresh") {
        const body = await readBody(request);
        return sendJson(response, 200, { ok: true, data: await app.refreshSubscription(body.id) });
      }
      if (request.method === "POST" && pathname === "/api/subscription") {
        const body = await readBody(request);
        return sendJson(response, 200, { ok: true, data: await app.importSubscription(body.url) });
      }
      if (request.method === "POST" && pathname === "/api/test") {
        const body = await readBody(request);
        return sendJson(response, 200, { ok: true, data: await app.testNodes(body.names, { samples: body.samples }) });
      }
      if (request.method === "POST" && pathname === "/api/connect") {
        const body = await readBody(request);
        // global 必须原样转发：代理页靠它走全局，之前这里丢掉字段，
        // 导致代理页其实按"游戏分流"建连，只是规则兜底成了全量代理。
        return sendJson(response, 200, {
          ok: true,
          data: await app.connect({ mode: body.mode, node: body.node, gameId: body.gameId, profile: body.profile, global: body.global === true, region: body.region }),
        });
      }
      if (request.method === "GET" && pathname === "/api/games") {
        return sendJson(response, 200, { ok: true, data: app.getGames() });
      }
      if (request.method === "POST" && pathname === "/api/games/refresh") {
        // 手动刷新列表：作废注册表/全盘目录缓存，重新全量扫描一遍并返回最新列表。
        return sendJson(response, 200, { ok: true, data: await app.refreshGames() });
      }
      if (request.method === "GET" && pathname === "/api/games/regions") {
        // 区服胶囊的数据：每个区服眼下有几条区内线路、哪个区服是直连。
        return sendJson(response, 200, { ok: true, data: app.gameRegionOptions(url.searchParams.get("id") || "") });
      }
      if (request.method === "POST" && pathname === "/api/games/path") {
        const body = await readBody(request);
        return sendJson(response, 200, { ok: true, data: app.setGamePath(body.id, body.path) });
      }
      if (request.method === "POST" && pathname === "/api/games/detect") {
        const body = await readBody(request);
        return sendJson(response, 200, { ok: true, data: app.detectGamePath(body.id) });
      }
      if (request.method === "POST" && pathname === "/api/games/browse") {
        const body = await readBody(request);
        return sendJson(response, 200, { ok: true, data: app.browseGamePath(body.id) });
      }
      if (request.method === "POST" && pathname === "/api/games/launch") {
        const body = await readBody(request);
        return sendJson(response, 200, { ok: true, data: app.launchGameClient(body.id) });
      }
      if (request.method === "GET" && pathname === "/api/steam") {
        return sendJson(response, 200, { ok: true, data: app.getSteamInfo() });
      }
      if (request.method === "POST" && pathname === "/api/steam/path") {
        const body = await readBody(request);
        return sendJson(response, 200, { ok: true, data: app.setSteamPath(body.path) });
      }
      if (request.method === "POST" && pathname === "/api/steam/browse") {
        return sendJson(response, 200, { ok: true, data: app.browseSteamPath() });
      }
      if (request.method === "POST" && pathname === "/api/steam/launch") {
        return sendJson(response, 200, { ok: true, data: app.launchSteamClient() });
      }
      if (request.method === "POST" && pathname === "/api/disconnect") {
        return sendJson(response, 200, { ok: true, data: await app.disconnect() });
      }
      if (request.method === "POST" && pathname === "/api/select") {
        const body = await readBody(request);
        return sendJson(response, 200, { ok: true, data: await app.selectNode(body.node) });
      }
      if (request.method === "POST" && pathname === "/api/settings") {
        const body = await readBody(request);
        return sendJson(response, 200, { ok: true, data: await app.updateSettings(body) });
      }
      if (request.method === "POST" && pathname === "/api/shutdown") {
        // 桌面程序退出前先走这里：结算时长、还原系统代理、停内核，再让进程自己退出。
        // 直接 taskkill /F 会让这些收尾全部跳过（累计时长虚高、系统代理残留）。
        const done = (async () => {
          try { await app.shutdown(); } catch {}
          setImmediate(() => process.exit(0));
        })();
        await done;
        return sendJson(response, 200, { ok: true, data: { stopping: true } });
      }
      sendJson(response, 404, { ok: false, error: "接口不存在" });
    } catch (error) {
      sendJson(response, error.code === "ELEVATION_REQUIRED" ? 403 : 400, {
        ok: false,
        error: error.message || String(error),
        code: error.code || null,
      });
    }
  });
}