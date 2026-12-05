import test, { after } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

import { rejectForeignRequest, createServer } from "../src/server.js";

const request = (headers) => ({ headers });

test("本机页面发来的接口请求放行", () => {
  assert.equal(rejectForeignRequest(request({ host: "127.0.0.1:8787" })), null);
  assert.equal(rejectForeignRequest(request({ host: "localhost:8787" })), null);
  assert.equal(rejectForeignRequest(request({ host: "127.0.0.1:8787", origin: "http://127.0.0.1:8787" })), null);
});

test("DNS rebinding 的 Host 是外部域名，必须拒绝", () => {
  const reason = rejectForeignRequest(request({ host: "evil.example.com" }));
  assert.match(String(reason), /Host/);
});

test("其它网站发起的跨站请求必须拒绝", () => {
  assert.match(String(rejectForeignRequest(request({ host: "127.0.0.1:8787", origin: "https://evil.example" }))), /Origin/);
  // 沙箱 iframe 的 Origin 是字符串 null，同样不认。
  assert.match(String(rejectForeignRequest(request({ host: "127.0.0.1:8787", origin: "null" }))), /Origin/);
});

test("用 --host 0.0.0.0 在局域网里打开时，IP 形式的 Host 仍然放行", () => {
  assert.equal(rejectForeignRequest(request({ host: "192.168.1.5:8787" })), null);
  assert.equal(rejectForeignRequest(request({ host: "192.168.1.5:8787", origin: "http://192.168.1.5:8787" })), null);
});

// 数据目录在模块加载时就定下来了，所以整个文件共用一个临时目录，逐条写入不同的 nodes.json。
const DATA_DIR = fs.mkdtempSync(path.join(os.tmpdir(), "xf-nodes-"));
process.env.XF_DATA_DIR = DATA_DIR;
const { AcceleratorApp } = await import("../src/app.js");

function startWith(nodesJson) {
  fs.writeFileSync(path.join(DATA_DIR, "nodes.json"), JSON.stringify(nodesJson), "utf8");
  const app = new AcceleratorApp();
  return app;
}

after(() => {
  fs.rmSync(DATA_DIR, { recursive: true, force: true });
});

test("nodes.json 被改坏时按「还没导入订阅」启动，而不是整个进程崩掉", () => {
  // 合法 JSON，但结构坏掉：subscriptions[0].nodes 是字符串，以前会在构造函数里 TypeError。
  const app = startWith({
    subscriptions: [{ id: 1, url: "https://example.com/sub", name: "订阅 1", nodes: "oops" }, null, { id: 2 }],
  });
  try {
    assert.equal(app.nodes.length, 0);
    assert.equal(app.subscriptions.length, 0);
  } finally {
    app.network.stop();
  }
});

test("nodes.json 里结构完整的订阅照常加载", () => {
  const app = startWith({
    subscriptions: [{
      id: 1,
      url: "https://example.com/sub",
      name: "订阅 1",
      nodes: [{ id: "n1", name: "HK-01", type: "vless", server: "hk.example.com", port: 443, proxy: { type: "vless" } }],
      format: "uri",
      importedAt: "2026-01-01T00:00:00.000Z",
    }],
  });
  try {
    assert.equal(app.nodes.length, 1);
    assert.equal(app.nodes[0].name, "HK-01");
  } finally {
    app.network.stop();
  }
});

test("还没导入订阅时打开 /api/config 只回 400，不会把服务打崩", async () => {
  // 以前先写 200 响应头再生成配置，生成抛错后 catch 再写一次头，
  // ERR_HTTP_HEADERS_SENT 会直接把整个进程带走（界面顺手点一下就能把加速器关掉）。
  const app = startWith({ subscriptions: [] });
  const server = createServer(app);
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const port = server.address().port;
  try {
    const first = await fetch("http://127.0.0.1:" + port + "/api/config");
    assert.equal(first.status, 400, "没有节点时应该回 400 而不是崩溃");
    const payload = await first.json();
    assert.match(String(payload.error), /没有可用节点/);
    // 服务还活着：再请求一次照常响应。
    const second = await fetch("http://127.0.0.1:" + port + "/api/status");
    assert.equal(second.status, 200);
  } finally {
    server.close();
    app.network.stop();
  }
});
