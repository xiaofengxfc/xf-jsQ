// 游戏库后台扫描：注册表查询、全盘目录探测、exe 图标提取都是阻塞型同步调用，
// 放在主线程会卡住 /api/status 这类高频接口，所以整个扫描丢到 worker 线程里。
import { parentPort, workerData } from "node:worker_threads";

async function main() {
  const { detectAllGames } = await import("./games.js");
  const savedPaths = workerData?.savedPaths || {};
  const games = detectAllGames(savedPaths, { withIcons: true });
  // 只有已安装的游戏需要回传：界面从不显示未安装条目，几百条白白占带宽。
  const installed = games.filter((game) => game.installed);
  return { games: installed, total: games.length, installed: installed.length };
}

main()
  .then((result) => parentPort.postMessage({ ok: true, ...result }))
  .catch((error) => parentPort.postMessage({ ok: false, error: error?.message || String(error) }));
