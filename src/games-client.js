// 主线程侧的游戏库扫描客户端：一次只跑一个任务，失败按空结果收场，绝不让接口挂住。
import { Worker } from "node:worker_threads";
import path from "node:path";
import { fileURLToPath } from "node:url";

const WORKER_FILE = path.join(path.dirname(fileURLToPath(import.meta.url)), "games-worker.js");
const TIMEOUT_MS = 60000;

let current = null;

export function isScanning() {
  return Boolean(current);
}

/** 后台扫描整份游戏清单（含未安装条目与图标）。重复调用复用同一个任务。 */
export function detect(savedPaths = {}) {
  if (current) return current;
  const task = new Promise((resolve, reject) => {
    const worker = new Worker(WORKER_FILE, {
      workerData: { savedPaths },
      env: { ...process.env },
      resourceLimits: { maxOldGenerationSizeMb: 512 },
    });
    let settled = false;
    const finish = (fn, value) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      worker.terminate().catch(() => {});
      current = null;
      fn(value);
    };
    const timer = setTimeout(() => finish(reject, new Error("游戏库扫描超时")), TIMEOUT_MS);
    timer.unref?.();
    worker.once("message", (message) => {
      if (message?.ok) finish(resolve, { games: message.games || [], total: message.total || 0, installed: message.installed || 0 });
      else finish(reject, new Error(message?.error || "游戏库扫描失败"));
    });
    worker.once("error", (error) => finish(reject, error));
    worker.once("exit", (code) => {
      if (code === 0) return;
      finish(reject, new Error("游戏库扫描线程异常退出（" + code + "）"));
    });
    worker.unref?.();
  });
  current = task;
  task.catch(() => {}).then(() => { if (current === task) current = null; });
  return task;
}
