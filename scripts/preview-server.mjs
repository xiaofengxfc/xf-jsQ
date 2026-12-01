// 本地预览服务：用假数据渲染两端界面，只用于看设计/截图，不碰真实内核。
// 用法：node scripts/preview-server.mjs --mode android|desktop --port 5181
import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const PUBLIC_DIR = path.join(ROOT, "public");
const SHARED_DIR = path.join(ROOT, "shared");
const ANDROID_WWW = path.join(ROOT, "android", "app", "src", "main", "assets", "www");

const MIME = {
  ".html": "text/html; charset=utf-8", ".js": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8", ".json": "application/json; charset=utf-8",
  ".svg": "image/svg+xml", ".png": "image/png", ".ico": "image/x-icon", ".webp": "image/webp",
};

const GAMES = [
  { id: "cs2", name: "CS2", short: "CS2", category: "FPS", installed: true, detectedPath: "C:\\Games\\cs2\\cs2.exe", icon: "/game-icons/cs2.png" },
  { id: "lol", name: "英雄联盟", short: "LOL", category: "MOBA", installed: true, detectedPath: "C:\\Games\\lol\\lol.exe", icon: "/game-icons/lol.png" },
  { id: "genshin", name: "原神", short: "原", category: "开放世界", installed: true, detectedPath: "C:\\Games\\genshin\\genshin.exe", icon: "/game-icons/genshin.png" },
  { id: "valorant", name: "无畏契约", short: "VAL", category: "FPS", installed: true, detectedPath: "C:\\Games\\valorant\\valorant.exe", icon: "/game-icons/valorant.png" },
  { id: "pubg", name: "PUBG", short: "PUBG", category: "战术竞技", installed: true, detectedPath: "C:\\Games\\pubg\\pubg.exe", icon: "/game-icons/pubg.png" },
  { id: "apex", name: "APEX 英雄", short: "APEX", category: "FPS", installed: true, detectedPath: "C:\\Games\\apex\\apex.exe", icon: "/game-icons/apex.png" },
  { id: "zzz", name: "绝区零", short: "绝", category: "动作", installed: true, detectedPath: "C:\\Games\\zzz\\zzz.exe", icon: "/game-icons/zzz.png" },
  { id: "starrail", name: "崩坏：星穹铁道", short: "星", category: "回合制", installed: true, detectedPath: "C:\\Games\\starrail\\starrail.exe", icon: "/game-icons/starrail.png" },
  { id: "dota2", name: "DOTA2", short: "D2", category: "MOBA", installed: true, detectedPath: "C:\\Games\\dota2\\dota2.exe", icon: "/game-icons/dota2.png" },
  { id: "naraka", name: "永劫无间", short: "永", category: "动作竞技", installed: true, detectedPath: "C:\\Games\\naraka\\naraka.exe", icon: "/game-icons/naraka.png" },
  { id: "overwatch", name: "守望先锋", short: "OW", category: "FPS", installed: true, detectedPath: "C:\\Games\\overwatch\\overwatch.exe", icon: "/game-icons/overwatch.png" },
  { id: "palworld", name: "幻兽帕鲁", short: "帕", category: "开放世界", installed: true, detectedPath: "C:\\Games\\palworld\\palworld.exe", icon: "/game-icons/palworld.png" },
];

let tick = 0;
// 假数据里的节点选择状态：state.pinned=false 表示自动模式（后端已经把自动选中的线路写进 selected），
// state.pinned=true 表示用户手动锁定。截图验收要能分别复现这两种状态。
const BEST_NODE = "HK-01 VLESS 优选";

function status(scenario, state) {
  tick += 1;
  const wave = Math.round(7 * Math.sin(tick / 2));
  const base = {
    connected: false, connecting: false, busy: null, warming: Boolean(state.warming),
    // 网络类型与连接时刻都照真实后端的形状给：界面只认这两个字段。
    network: { type: state.networkType || "wifi" },
    connectedSince: 0,
    nodes: [
      { name: "HK-01 VLESS 优选", type: "vless", server: "hk01.example.com", port: 443, latency: { avg: 68 + wave, min: 61, max: 92, jitter: 4, loss: 0, score: 74 } },
      { name: "JP-02 Hysteria2", type: "hysteria2", server: "jp02.example.com", port: 443, latency: { avg: 92, min: 84, max: 120, jitter: 7, loss: 0.01, score: 110 } },
      { name: "SG-03 Trojan", type: "trojan", server: "sg03.example.com", port: 443, latency: { avg: 135, min: 121, max: 180, jitter: 12, loss: 0.03, score: 160 } },
      { name: "US-04 VMess 备用", type: "vmess", server: "us04.example.com", port: 80, latency: null, tested: true },
    ],
    test: { running: state.warming, tested: state.warming ? 3 : 4, total: 4, alive: 2, startedAt: Date.now() },
    selected: state.pinned ? state.selectedNode : BEST_NODE,
    subscription: { count: 12, url: "https://example.com/sub", format: "clash" },
    settings: {
      mode: "tun", gamePackages: ["cs2"], mixedPort: 7890, autoSelect: state.autoSelect, pinned: state.pinned,
      lastTestAt: Date.now(), autoInterval: 60, fullTestInterval: 300, splitChina: true,
      testUrl: "https://www.gstatic.com/generate_204", switchMargin: 20,
    },
    core: { running: true, version: "1.19.0", admin: true, pid: 4242, uptime: 23 * 1000 },
    stats: { download: 3145728, upload: 524288 },
    version: "0.4.2", activeGame: null, globalProxy: false, subscriptions: [], logs: [],
  };
  if (scenario === "game") {
    const active = GAMES.find((game) => game.id === state.activeGameId) || GAMES[0];
    return { ...base, connected: true, connectedSince: state.connectedAt || Date.now() - 227000, scope: "game", activeGame: { id: active.id, name: active.name } };
  }
  if (scenario === "global") {
    return { ...base, connected: true, connectedSince: state.connectedAt || Date.now() - 227000, scope: "global", globalProxy: true };
  }
  return { ...base, scope: "idle" };
}

function serveFile(response, filePath) {
  fs.readFile(filePath, (error, data) => {
    if (error) {
      response.writeHead(404, { "Content-Type": "text/plain; charset=utf-8" });
      response.end("Not found");
      return;
    }
    response.writeHead(200, {
      "Content-Type": MIME[path.extname(filePath).toLowerCase()] || "application/octet-stream",
      "Cache-Control": "no-store",
      "Content-Length": data.length,
    });
    response.end(data);
  });
}

export function startPreview({ mode = "desktop", port = 5181 } = {}) {
  let currentScenario = "idle";
  const state = { selectedNode: "", pinned: false, autoSelect: true, activeGameId: "", warming: false };
  // 验收用：按顺序记录页面真正发出的写操作，用来确认「先建连、再启动游戏」。
  const requests = [];
  const server = http.createServer(async (request, response) => {
    const url = new URL(request.url, "http://127.0.0.1");
    const pathname = url.pathname;
    if (pathname === "/frame") {
      const width = Number(url.searchParams.get("w") || 390);
      const height = Number(url.searchParams.get("h") || 844);
      const src = url.searchParams.get("src") || "/";
      const scenario = url.searchParams.get("scenario") || "idle";
      const click = url.searchParams.get("click") || "";
      const network = url.searchParams.get("network") || "";
      const since = url.searchParams.get("since") || "";
      // 先切好状态再挂 iframe，页面加载时拿到的就是目标场景；click 用来验证点选交互。
      const html = "<!doctype html><meta charset=utf-8><style>html,body{margin:0;background:#eef1f6}"
        + "iframe{border:0;display:block;width:" + width + "px;height:" + height + "px;background:#fff}</style>"
        + '<iframe id="f" src="about:blank"></iframe>'
        + "<script>fetch('/api/__scenario?name=" + encodeURIComponent(scenario)
        + (network ? "&network=" + encodeURIComponent(network) : "")
        + (since ? "&since=" + encodeURIComponent(since) : "") + "')"
        + ".then(function(){var f=document.getElementById('f');"
        + "f.onload=function(){setTimeout(function(){var parts=" + JSON.stringify(click) + ".split('||');var i=0;"
        + "function step(){if(i>=parts.length)return;var el=null;try{el=f.contentDocument.querySelector(parts[i])}catch(e){}if(el)el.click();i++;setTimeout(step,500)}step()},600)};"
        + "f.src='" + src.replace(/'/g, "\\'") + "'})</script>";
      response.writeHead(200, { "Content-Type": "text/html; charset=utf-8", "Cache-Control": "no-store" });
      return response.end(html);
    }
    if (pathname === "/api/__scenario") {
      currentScenario = url.searchParams.get("name") || "idle";
      // 截图/断言要知道确定的值：network 指定网络类型，since 指定已加速多少秒。
      const network = url.searchParams.get("network");
      if (network) state.networkType = network;
      const since = url.searchParams.get("since");
      state.connectedAt = Date.now() - (since === null ? 227 : Math.max(0, Number(since) || 0)) * 1000;
      requests.length = 0;
      response.writeHead(200, { "Content-Type": "application/json; charset=utf-8" });
      return response.end(JSON.stringify({ ok: true, data: currentScenario }));
    }
    if (pathname === "/api/__warming") {
      state.warming = url.searchParams.get("value") === "1";
      response.writeHead(200, { "Content-Type": "application/json; charset=utf-8", "Cache-Control": "no-store" });
      return response.end(JSON.stringify({ ok: true, data: { warming: state.warming } }));
    }
    if (pathname === "/api/__requests") {
      response.writeHead(200, { "Content-Type": "application/json; charset=utf-8", "Cache-Control": "no-store" });
      return response.end(JSON.stringify({ ok: true, data: requests }));
    }
    if (pathname === "/api/connect" || pathname === "/api/games/launch" || pathname === "/api/disconnect" || pathname === "/api/select") {
      const chunks = [];
      for await (const chunk of request) chunks.push(chunk);
      let body = {};
      try { body = JSON.parse(Buffer.concat(chunks).toString("utf8") || "{}"); } catch {}
      requests.push({ path: pathname, body });
      if (pathname === "/api/connect") {
        // 建连后进入「按游戏加速」状态，后续轮询能拿到 connected。
        currentScenario = "game";
        state.activeGameId = String(body.gameId || "");
        // 每次建连都是新的一次：已加速从 0 开始计时。
        state.connectedAt = Date.now();
      } else if (pathname === "/api/disconnect") {
        currentScenario = "idle";
        state.activeGameId = "";
        state.connectedAt = 0;
      } else if (pathname === "/api/select") {
        // 选了具体节点就锁定；选「自动选择」（空值）就解锁，和真实后端语义一致。
        state.selectedNode = String(body.node || "");
        state.pinned = Boolean(state.selectedNode);
      }
      response.writeHead(200, { "Content-Type": "application/json; charset=utf-8", "Cache-Control": "no-store" });
      return response.end(JSON.stringify({ ok: true, data: pathname === "/api/games/launch" ? { path: "C:/Games/" + body.id } : status(currentScenario, state) }));
    }
    if (pathname === "/api/settings") {
      const chunks = [];
      for await (const chunk of request) chunks.push(chunk);
      try {
        const body = JSON.parse(Buffer.concat(chunks).toString("utf8") || "{}");
        if (body.autoSelect !== undefined) state.autoSelect = Boolean(body.autoSelect);
        // 重新打开「自动选择」等于解锁，和电脑端后端一致。
        if (body.autoSelect === true) state.pinned = false;
      } catch {}
      response.writeHead(200, { "Content-Type": "application/json; charset=utf-8", "Cache-Control": "no-store" });
      return response.end(JSON.stringify({ ok: true, data: status(currentScenario, state) }));
    }
    if (pathname.startsWith("/api/")) {
      const scenario = url.searchParams.get("scenario") || currentScenario;
      if (pathname === "/api/status") {
        const body = JSON.stringify({ ok: true, data: status(scenario, state) });
        response.writeHead(200, { "Content-Type": "application/json; charset=utf-8", "Cache-Control": "no-store" });
        return response.end(body);
      }
      if (pathname === "/api/games") {
        // 手机端读 data.games，电脑端读 data 本身是数组。
        const body = JSON.stringify({ ok: true, data: mode === "android" ? { games: GAMES } : GAMES });
        response.writeHead(200, { "Content-Type": "application/json; charset=utf-8", "Cache-Control": "no-store" });
        return response.end(body);
      }
      response.writeHead(200, { "Content-Type": "application/json; charset=utf-8" });
      return response.end(JSON.stringify({ ok: true, data: {} }));
    }
    if (pathname.startsWith("/game-icons/")) return serveFile(response, path.join(PUBLIC_DIR, pathname.slice(1)));
    if (pathname.startsWith("/shared/")) return serveFile(response, path.join(SHARED_DIR, pathname.slice("/shared/".length)));
    const baseDir = mode === "android" ? ANDROID_WWW : PUBLIC_DIR;
    const relative = pathname === "/"
      ? "index.html"
      : pathname === "/settings" || pathname === "/settings/"
        ? "settings.html"
        : pathname === "/proxy" || pathname === "/proxy/"
          ? "proxy.html"
          : pathname.replace(/^\/+/, "");
    const filePath = path.resolve(baseDir, relative);
    if (!filePath.startsWith(baseDir + path.sep)) { response.writeHead(403); return response.end("Forbidden"); }
    return serveFile(response, filePath);
  });
  return new Promise((resolve) => server.listen(port, "127.0.0.1", () => resolve({ server, port })));
}

const args = process.argv.slice(2);
if (args.includes("--run")) {
  const mode = args[args.indexOf("--mode") + 1] || "desktop";
  const port = Number(args[args.indexOf("--port") + 1] || 5181);
  const { port: actual } = await startPreview({ mode, port });
  console.log("preview " + mode + " http://127.0.0.1:" + actual + "/");
}
