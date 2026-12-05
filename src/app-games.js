// 游戏库相关方法：从 app.js 拆出来，那个类越滚越大，继续堆下去不好读也不好改。
// 这里只放游戏库、Steam 路径与启动游戏；连接、测速、自愈仍留在 app.js。
import fs from "node:fs";
import path from "node:path";
import * as gamesWorker from "./games-client.js";
import { GAMES, catalogEntry, detectGame, detectInstalled, gameBrowseFilter, getGame, invalidateGamesCache, launchGame, localExtras, mergeScannedGames, sortGames, gamesSignature, validateGamePath } from "./games.js";
import { browseForExecutable, findSteamApp, launchSteam, launchSteamGame, resolveSteamRoot, steamInfo } from "./steam.js";
import { SETTINGS_FILE, writeJson } from "./app-store.js";
import { defaultRegionId, gameRegionsFor, isGlobalInstallPath, pickRegion, regionPlan } from "../shared/server-regions.js";

// 挂到 AcceleratorApp.prototype 上，调用方式（this.getGames() 等）完全不变。
export const gameLibraryMethods = {
savedGamePaths() {
  const saved = { ...(this.settings.gamePaths || {}) };
  if (this.settings.steamPath) saved.steam = this.settings.gamePaths?.steam || this.settings.steamPath;
  return saved;
}

/**
 * 游戏库：同步只判定已安装的那几款（读本机扫描索引，几十毫秒），
 * 剩下几百款未安装条目和每个 exe 的图标都交给后台 worker 补。
 * 以前这里同步起 PowerShell 查注册表，把事件循环堵住一秒多，/api/status 也跟着卡。
 */,

getGames(force = false) {
  const now = Date.now();
  if (!force && this.gamesCache && now - this.gamesCache.at < 30000) return this.gamesCache.games;
  const saved = this.savedGamePaths();
  const games = this.collectInstalledGames(saved);
  this.setGamesCache(games);
  this.refreshGameLibrary(saved);
  return games;
}

/** 同步部分：内置清单里哪些装了 + 本机扫描出来的游戏。 */,

collectInstalledGames(saved = this.savedGamePaths()) {
  const installed = [];
  for (const [index, game] of GAMES.entries()) {
    const detected = detectInstalled(game, saved);
    if (detected) installed.push(catalogEntry(game, index, detected, saved));
  }
  return sortGames([...installed, ...localExtras(saved)]);
}

/** 后台补全未安装条目与图标；已经装好的那几款不替换，界面不闪。 */,

refreshGameLibrary(saved = null) {
  if (this.gamesScan) return this.gamesScan;
  const paths = saved || this.savedGamePaths();
  const task = gamesWorker.detect(paths)
    .then((result) => {
      if (this.gamesDirty) {
        // 扫描途中改过路径/装了游戏：这批结果作废，按新路径再来一次。
        this.gamesDirty = false;
        this.gamesScan = null;
        return this.refreshGameLibrary(this.savedGamePaths());
      }
      // 界面只显示已安装的游戏，接口也只回这些：未安装的几百款留在 worker 里
      // 用来判定"有没有装"和取图标，不往浏览器发（以前一次 172KB）。
      // 扫描到而库里还没有的（经 HoYoPlay 装的绝区零国际服这类）要真的加进列表：
      // 以前这里只更新已有条目，窗口开着时新装的游戏永远不出现。
      const merged = mergeScannedGames(this.gamesCache?.games || [], result.games || []);
      this.setGamesCache(merged);
      this.log("游戏库扫描完成: 已安装 " + merged.length + " 款 / 清单 " + (result.total || 0) + " 款");
      return merged;
    })
    .catch((error) => {
      this.log("游戏库后台扫描失败: " + (error.message || error), "error");
      return this.gamesCache?.games || [];
    })
    .finally(() => { if (this.gamesScan === task) this.gamesScan = null; });
  this.gamesScan = task;
  return task;
},

/**
 * 写回游戏库缓存，并在列表真的变了（id 或安装路径不同）时把轮次 +1。
 * 界面轮询 status 看到轮次变化才重新拉一次列表：窗口开着装上游戏也能自己出现。
 */
setGamesCache(games) {
  const previous = this.gamesCache?.games;
  if (previous && gamesSignature(previous) !== gamesSignature(games)) {
    this.gamesRevision = (this.gamesRevision || 0) + 1;
  }
  this.gamesCache = { at: Date.now(), games };
  return games;
},

/**
 * 刷新游戏库（工具栏的「刷新」按钮）：
 * 注册表、全盘目录、本机扫描三处缓存都带 5 分钟 TTL，不清掉的话刚装的游戏要等过期才认得到。
 * 只有全量扫描会去查注册表与启动器目录，所以点一次就把全量扫描等完，直接返回新列表。
 */
async refreshGames() {
  // 扫描 worker 是单例：正扫着的时候再调用会拿到那一批旧结果，先等它结束再重扫。
  if (this.gamesScan) {
    try { await this.gamesScan; } catch {}
  }
  invalidateGamesCache();
  this.gamesCache = null;
  this.gamesScan = null;
  this.gamesDirty = false;
  const saved = this.savedGamePaths();
  this.setGamesCache(this.collectInstalledGames(saved));
  const games = await this.refreshGameLibrary(saved);
  this.log("手动刷新游戏库: 已安装 " + games.length + " 款");
  return games;
},

/** 本机装的是不是国际客户端：同款游戏国服/国际服 exe 同名，只能看安装路径。 */
isGlobalInstall(gameId) {
  const entry = (this.gamesCache?.games || []).find((game) => game.id === gameId);
  const detectedPath = entry?.detectedPath || this.settings.gamePaths?.[gameId] || "";
  return isGlobalInstallPath(detectedPath);
},

setGamePath(id, input) {
  const game = getGame(id, this.settings.steamPath);
  if (!game) throw new Error("未知游戏");
  const resolved = validateGamePath(input);
  this.settings.gamePaths = { ...(this.settings.gamePaths || {}), [game.id]: resolved };
  if (game.id === "steam") this.settings.steamPath = path.dirname(resolved);
  this.gamesCache = null;
  this.gamesDirty = true;
  invalidateGamesCache();
  writeJson(SETTINGS_FILE, this.settings);
  this.log("游戏路径已设置: " + game.name + " → " + resolved);
  return { gameId: game.id, path: resolved };
},

browseGamePath(id) {
  const game = getGame(id, this.settings.steamPath);
  if (!game) throw new Error("未知游戏");
  const selected = browseForExecutable("选择 " + game.name + " 的可执行文件", gameBrowseFilter(game));
  if (!selected) return { cancelled: true };
  return { cancelled: false, ...this.setGamePath(game.id, selected) };
},

detectGamePath(id) {
  const game = getGame(id, this.settings.steamPath);
  if (!game) throw new Error("未知游戏");
  const saved = this.settings.gamePaths?.[game.id] || (game.id === "steam" ? this.settings.steamPath : "");
  const detected = detectGame(game.id, { ...(this.settings.gamePaths || {}), steam: saved });
  if (!detected) {
    const error = new Error("没有自动找到 " + game.name + " 的安装路径");
    error.code = "GAME_PATH_REQUIRED";
    throw error;
  }
  return { ...this.setGamePath(game.id, detected.path), source: detected.source };
},

launchGameClient(id) {
  const game = getGame(id, this.settings.steamPath);
  if (!game) throw new Error("未知游戏");
  const saved = this.settings.gamePaths?.[game.id] || (game.id === "steam" ? this.settings.steamPath : "");
  const detected = detectGame(game.id, { ...(this.settings.gamePaths || {}), steam: saved });
  let filePath = null;
  if (saved && fs.existsSync(saved) && fs.statSync(saved).isFile()) filePath = saved;
  if (!filePath) filePath = detected?.path;
  if (!filePath) {
    const error = new Error("没有找到 " + game.name + " 的安装路径，请先选择游戏可执行文件");
    error.code = "GAME_PATH_REQUIRED";
    throw error;
  }
  // Steam 游戏交给 Steam 客户端启动（不走子进程，避免继承本程序的管理员权限）。
  // 以管理员跑 TUN 时直接 spawn 游戏会让 Steamworks 连不上普通权限的 Steam 客户端，
  // 游戏就报 "This game requires you to be logged into Steam while playing"。
  let app = game.steam ? null : findSteamApp({ ...game, detectedPath: filePath }, this.settings.steamPath);
  // 自动抓来的 Steam 游戏没有 steamFolders，目录名也未必对得上：识别源是 Steam 就按 appid 启动。
  if (!app && game.steamAppId && detected?.source === "steam") app = { appid: game.steamAppId };
  if (app?.appid) {
    const result = launchSteamGame(app.appid);
    this.log("通过 Steam 启动 " + game.name + "（appid " + app.appid + "）");
    return { ...result, path: filePath, via: "steam" };
  }
  const result = launchGame(filePath);
  this.log("正在启动 " + game.name + ": " + result.path + "（经 shell，非管理员权限）");
  return { ...result, via: "exe" };
},

getSteamInfo(force = false) {
  const now = Date.now();
  if (!force && this.steamCache && now - this.steamCache.at < 60000) return this.steamCache.value;
  const info = steamInfo(this.settings.steamPath);
  this.steamCache = { at: now, value: info };
  return info;
},

setSteamPath(input) {
  const root = resolveSteamRoot(input);
  if (!root) throw new Error("没有找到 Steam，请选择 steam.exe 或 Steam 安装目录");
  this.settings.steamPath = root;
  this.steamCache = null;
  this.gamesCache = null;
  this.gamesDirty = true;
  invalidateGamesCache();
  writeJson(SETTINGS_FILE, this.settings);
  this.log("Steam 路径已设置: " + root);
  return this.getSteamInfo(true);
},

browseSteamPath() {
  const selected = browseForExecutable("选择 Steam 安装目录中的 steam.exe", "Steam (steam.exe)|steam.exe|可执行文件 (*.exe)|*.exe");
  if (!selected) return { cancelled: true, ...this.getSteamInfo() };
  return { cancelled: false, ...this.setSteamPath(selected) };
},

launchSteamClient() {
  const result = launchSteam(this.settings.steamPath);
  this.log("正在打开 Steam: " + result.path);
  return result;
},

/**
 * 「这款游戏有哪些区服、每个区服眼下有几条区内线路」。
 * 界面在选中游戏时调一次：区服胶囊带线路数，没线路的区服（比如国服没有国内节点）
 * 直接标成「直连」，用户点加速前就知道会发生什么，不用先连一次再失败。
 */
gameRegionOptions(id) {
  const game = getGame(id, this.settings.steamPath);
  if (!game) throw new Error("未知游戏");
  const regions = gameRegionsFor(game.id, game);
  const saved = this.settings.gameRegions?.[game.id] || "";
  // 没存过区服时：国际客户端（HoYoPlay 装的绝区零/原神等）默认国际服，
  // 否则默认落在国服会被判成「直连」，用户看到的是「无需加速」，国际服一次都没选中。
  const fallback = defaultRegionId(regions, { globalInstall: this.isGlobalInstall(game.id) });
  const selected = pickRegion(regions, saved || fallback);
  return {
    gameId: game.id,
    selected: selected?.id || "",
    regions: regions.map((region) => {
      const plan = regionPlan(region, this.nodes);
      return { id: region.id, name: region.name, target: region.target, mode: plan.mode, nodes: plan.candidates.length };
    }),
  };
}
};
