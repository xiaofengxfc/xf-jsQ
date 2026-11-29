import { spawn } from "node:child_process";
import { AcceleratorApp } from "./app.js";
import { createServer } from "./server.js";

const args = process.argv.slice(2);
function argValue(name, fallback) {
  const index = args.indexOf(name);
  return index !== -1 && args[index + 1] ? args[index + 1] : fallback;
}

const host = argValue("--host", "127.0.0.1");
const port = Number(argValue("--port", process.env.PORT || 8787));
const shouldOpen = !args.includes("--no-open");

const app = new AcceleratorApp();
const server = createServer(app);

server.listen(port, host, () => {
  const url = "http://" + host + ":" + port;
  app.recoverSystemProxy();
  app.log("控制台已启动: " + url);
  app.warmup().catch((error) => app.log("启动预热失败: " + error.message, "error"));
  console.log("");
  console.log("  XF Accelerator 控制台");
  console.log("  " + url);
  console.log("");
  if (shouldOpen) {
    spawn("cmd", ["/c", "start", "", url], { windowsHide: true, detached: true, stdio: "ignore" }).unref();
  }
});

server.on("error", (error) => {
  if (error.code === "EADDRINUSE") {
    const url = "http://" + host + ":" + port;
    console.error("端口 " + port + " 已被占用，可能已经有一个控制台在运行。");
    console.error("正在打开现有控制台：" + url);
    spawn("cmd", ["/c", "start", "", url], { windowsHide: true, detached: true, stdio: "ignore" }).unref();
    process.exit(0);
  }
  console.error("服务启动失败:", error.message);
  process.exit(1);
});

let closing = false;
async function shutdown(signal) {
  if (closing) return;
  closing = true;
  console.log("\n正在退出 (" + signal + ") ...");
  server.close();
  await app.shutdown();
  process.exit(0);
}

process.on("SIGINT", () => shutdown("SIGINT"));
process.on("SIGTERM", () => shutdown("SIGTERM"));
