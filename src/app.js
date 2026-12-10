import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { PROJECT_ROOT, MihomoCore, corePath, isAdmin } from "./core.js";
import { fetchSubscription } from "./subscription.js";
import { buildMihomoConfig, renderMihomoConfig } from "./config.js";
import { measureAll, AutoSelector, BACKUP_TEST_URLS, allProbesFailed, gameWindowOf, mergeProbeResult, planAutoRound, planTestBatch, GAME_BATCH_SIZE } from "./latency.js";
import { backupSystemProxy, clearSystemProxy, getSystemProxy, setSystemProxy } from "./systemproxy.js";
import { browseForExecutable, findSteamApp, launchSteam, launchSteamGame, resolveSteamRoot, steamInfo } from "./steam.js";
import { gameLibraryMethods } from "./app-games.js";
import { recoveryMethods } from "./app-recovery.js";
import * as gamesWorker from "./games-client.js";
import { GAMES, catalogEntry, detectGame, detectInstalled, gameBrowseFilter, gameProfile, getGame, invalidateGamesCache, launchGame, localExtras, sortGames, validateGamePath } from "./games.js";
import { NetworkMonitor } from "./network.js";
import { appendWithRotation } from "./log-rotate.js";
import { snapshotProcesses, findGameProcess } from "./processes.js";
import { nodeRegion, defaultRegionId, gameRegionsFor, pickRegion, regionPlan } from "../shared/server-regions.js";
import { baseNameOf } from "./path-utils.js";
import { markSessionStart, readUsage, recoverDanglingSegment, settleSegment } from "./usage.js";

const APP_VERSION = JSON.parse(fs.readFileSync(path.join(PROJECT_ROOT, "package.json"), "utf8")).version;
const DATA_DIR = process.env.XF_DATA_DIR ? path.resolve(process.env.XF_DATA_DIR) : path.join(PROJECT_ROOT, "data");
const SETTINGS_FILE = path.join(DATA_DIR, "settings.json");
const NODES_FILE = path.join(DATA_DIR, "nodes.json");
const APP_LOG = path.join(DATA_DIR, "app.log");

export const DEFAULT_SETTINGS = {
  subscriptionUrl: "",
  mode: "tun",
  autoSelect: true,
  testUrl: "https://www.gstatic.com/generate_204",
  autoInterval: 60,
  // 全量测速间隔（秒）：只探当前线路之外，定期重新扫一遍全部节点。
  // 之前每 60 秒就全量测 178 个节点，等于一直在后台测速。
  fullTestInterval: 300,
  samples: 3,
  switchMargin: 20,
  mixedPort: 7890,
  controlPort: 9090,
  splitChina: true,
  gameProcesses: [],
  steamPath: "",
  gamePaths: {},
  selectedNode: "",
  pinnedNode: false,
  tunStack: "mixed",
  // TUN 网卡 MTU 用 mihomo 自己的默认值 9000。写死 1500 时，隧道里的大包还要被代理协议
  // 再包一层（超过 1500 就会二次分片），下载和视频的表现就是"慢、卡、断"。
  tunMtu: 9000,
  urlTestInterval: 300,
  tolerance: 30,
  // 每款游戏上次选过的区服（游戏 id → 区服 id）：切回这款游戏还按上次的服加速。
  gameRegions: {},
};

/** 老版本把 TUN MTU 写死成 1500（mihomo 默认 9000）；设置页没有 MTU 开关，存着的 1500 就是旧默认值。 */
export function upgradeSettings(settings) {
  const next = { ...(settings || {}) };
  if (Number(next.tunMtu) === 1500) next.tunMtu = DEFAULT_SETTINGS.tunMtu;
  return next;
}

/**
 * 测速目标必须是 http/https 链接：存着「www.gstatic.com/generate_204」这类缺协议的写法，
 * 内核的每一次测速都会失败，界面上一百多个节点就全成了「不可用」，而节点其实好好的。
 */
export function normalizeTestUrl(value) {
  const text = String(value ?? "").trim();
  if (!text) return DEFAULT_SETTINGS.testUrl;
  try {
    const parsed = new URL(text);
    return /^https?:$/.test(parsed.protocol) ? parsed.toString() : DEFAULT_SETTINGS.testUrl;
  } catch {
    return DEFAULT_SETTINGS.testUrl;
  }
}

/** 连接成功后的静默期：这段时间内不做后台全量测速，先把刚建立的连接让给用户。 */
const FULL_TEST_GRACE_MS = 90000;

/**
 * 后台一轮测速的规模。每轮只测这么多条（当前线路 + 没测过的 + 历史最优 + 轮转补足），
 * 而不是把 178 个节点全扫一遍：绝大多数探测只是在重新确认"这条已知很慢"。
 */
const TEST_BATCH_SIZE = 40;

/** 游戏流量采样窗口：两次 /connections 相减算速率。 */
const GAME_TRAFFIC_WINDOW_MS = 700;
/** 流量画像缓存时长：一次决策里"判定 + 写日志 + 待换线复查"会连着读几次。 */
const GAME_TRAFFIC_CACHE_MS = 3000;
/** 对局中被暂缓的换线：隔这么久复查一次流量窗口。 */
const PENDING_CHECK_MS = 15000;

const EDITABLE_SETTINGS = new Set([
  "subscriptionUrl", "mode", "autoSelect", "testUrl", "autoInterval", "fullTestInterval", "samples",
  "switchMargin", "mixedPort", "controlPort", "splitChina", "gameProcesses",
  "tunStack", "tunMtu", "urlTestInterval", "tolerance",
]);

function readJson(file, fallback) {
  try { return JSON.parse(fs.readFileSync(file, "utf8")); } catch { return fallback; }
}

function writeJson(file, value) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, JSON.stringify(value, null, 2), "utf8");
}

export class AcceleratorApp {
  constructor() {
    fs.mkdirSync(DATA_DIR, { recursive: true });
    this.settings = upgradeSettings({ ...DEFAULT_SETTINGS, ...readJson(SETTINGS_FILE, {}) });
    this.settings.testUrl = normalizeTestUrl(this.settings.testUrl);
    const cached = readJson(NODES_FILE, null);
    // 手动改坏/旧版本写坏的 nodes.json 不能让程序起不来：
    // 只保留结构完整的订阅，全都不可用时按"还没导入订阅"继续启动。
    const cachedSubscriptions = Array.isArray(cached?.subscriptions)
      ? cached.subscriptions.filter((item) => item && typeof item === "object" && Array.isArray(item.nodes))
      : [];
    // 兼容老数据：以前只存一个节点数组，升级后把它当成"订阅 1"继续用。
    this.subscriptions = cachedSubscriptions.length
      ? cachedSubscriptions
      : (Array.isArray(cached?.nodes) && cached.nodes.length
        ? [{
          id: 1,
          url: this.settings.subscriptionUrl || "",
          name: "订阅 1",
          nodes: cached.nodes.filter((node) => node && typeof node === "object").map((node) => ({ ...node, proxy: { ...node.proxy, name: node.name } })),
          format: cached?.subscription?.format || null,
          importedAt: cached?.subscription?.importedAt || null,
        }]
        : []);
    this.nodes = [];
    this.subscription = { url: "", importedAt: null, count: 0, format: null };
    this.rebuildNodeList();
    this.secret = crypto.randomBytes(12).toString("hex");
    this.core = new MihomoCore({ dataDir: DATA_DIR });
    this.selector = new AutoSelector({ margin: Number(this.settings.switchMargin) || 20, confirm: 2 });
    this.latencies = new Map();
    this.events = [];
    this.selected = this.settings.selectedNode && this.nodes.some((node) => node.name === this.settings.selectedNode)
      ? this.settings.selectedNode
      : null;
    this.warming = false;
    this.activeGame = null;
    // 本次连接的区服（{id,name,target}）与方案：node=只用区内节点，fallback=区内没节点，
    // 只能借用现有节点（界面要提示），auto=没有区服概念的游戏，沿用全局测速。
    this.activeRegion = null;
    this.activeRegionMode = "";
    this.activeRegionNodes = [];
    this.globalProxy = false;
    this.steamCache = null;
    this.gamesCache = null;
    // 游戏库后台扫描状态：同步只判定"已安装"，其余条目与图标由 worker 补。
    this.gamesScan = null;
    this.gamesDirty = false;
    // 游戏库轮次：后台扫描补进新游戏时 +1，界面据此重新拉一次列表。
    this.gamesRevision = 0;
    this.connected = false;
    // 连接成功那一刻；「已加速」按它算，不能拿内核进程启动时间顶替（换线路/改设置都会重启内核）。
    this.connectedAt = null;
    // 累计加速时长：启动先把上次没结算的一段补上（进程被杀时遗留的 since），再读出总数。
    this.usage = recoverDanglingSegment(DATA_DIR);
    this.network = new NetworkMonitor();
    this.network.start();
    this.busy = null;
    this.lastError = null;
    this.lastTestAt = null;
    this.lastSwitch = null;
    this.lastDecision = null;
    // 上一次「暂缓换线」的日志内容：同一原因只记一次。
    this.lastSwitchHold = null;
    this.autoTimer = null;
    this.firstRoundTimer = null;
    this.coreExitTimer = null;
    this.probedOnce = false;
    this.autoRunning = false;
    this.testProgress = { running: false, tested: 0, total: 0, alive: 0, startedAt: null };
    this.testedNodes = new Set();
    // 后台批量测速的轮转游标：每轮从上次停下的位置继续，保证全表会被慢慢覆盖。
    this.testBatchCursor = 0;
    this.lastFullTestAt = 0;
    // 全量测速的最早开始时刻：刚连上时先让连接跑一会儿，别一建连就扫 178 个节点。
    this.fullTestNotBefore = 0;
    this.gameRunningCache = null;
    // 游戏流量画像缓存（{at, value}）：一次决策里会被读好几次。
    this.gameTrafficCache = null;
    // 对局中被暂缓的换线（候选名 + 复查定时器）：等流量落到大厅/空闲窗口再落地。
    this.pendingSwitch = null;
    this.pendingTimer = null;
    this.proxyCache = { at: 0, value: getSystemProxy() };
    this.coreVersion = this.detectCoreVersion();
    this.scheduler = globalThis["set" + "Interval"];
    this.canceller = globalThis["clear" + "Interval"];
    // 连接自愈状态：心跳、内核监护、网络变化都汇总到这里。
    this.healthTimer = null;
    this.healthFailures = 0;
    this.healthChecking = false;
    this.healthLastTick = 0;
    this.recovering = false;
    this.recoverCount = 0;
    this.lastRecoverAt = 0;
    this.coreRestarts = [];
    this.nodeFailures = 0;
    // 最近判定失效的节点（名字 → 时间）：恢复时先避开它们，别一头撞回同一个死节点。
    this.deadNodes = new Map();
    this.lastConnectOptions = null;
    this.lastConfig = null;
    this.core.onExit = (info) => this.handleCoreExit(info);
    this.network.onChange = (value, previous) => this.handleNetworkChange(value, previous);
  }

  detectCoreVersion() {
    const exe = corePath();
    if (!exe) return null;
    const result = spawnSync(exe, ["-v"], { encoding: "utf8", windowsHide: true, timeout: 15000 });
    const match = String(result.stdout || "").match(/v(\d+\.\d+\.\d+)/);
    return match ? match[1] : null;
  }

  log(line, level = "info") {
    const entry = { time: new Date().toISOString(), level, line: String(line) };
    this.events.push(entry);
    if (this.events.length > 400) this.events.splice(0, this.events.length - 400);
    try { appendWithRotation(APP_LOG, "[" + entry.time + "] [" + level + "] " + entry.line + "\n"); } catch {}
  }

  buildConfig(mode = this.settings.mode, extraProcesses = [], profile = null, globalProxy = false, regionNodes = []) {
    const gameProcesses = [...new Set([...(this.settings.gameProcesses || []), ...extraProcesses])];
    return buildMihomoConfig({
      nodes: this.nodes,
      mode,
      testUrl: this.settings.testUrl,
      settings: { ...this.settings, gameProcesses, profile, globalProxy, regionNodes, secret: this.secret },
    });
  }

  configPreview() {
    return renderMihomoConfig({
      nodes: this.nodes,
      mode: this.settings.mode,
      testUrl: this.settings.testUrl,
      settings: { ...this.settings, regionNodes: this.activeRegionNodes, secret: "***" },
    });
  }

  recoverSystemProxy() {
    const backupFile = path.join(DATA_DIR, "proxy-backup.json");
    if (!fs.existsSync(backupFile)) return;
    const current = getSystemProxy();
    const port = Number(this.settings.mixedPort) || 7890;
    if (current.enabled && String(current.server).includes("127.0.0.1:" + port)) {
      try {
        clearSystemProxy(DATA_DIR);
        this.log("检测到上次未恢复的系统代理，已还原");
      } catch (error) {
        this.log("恢复系统代理失败: " + error.message, "error");
      }
    }
  }

  systemProxyInfo(force = false) {
    const now = Date.now();
    if (!force && now - this.proxyCache.at < 10000) return this.proxyCache.value;
    try { this.proxyCache = { at: now, value: getSystemProxy() }; }
    catch { this.proxyCache = { at: now, value: { enabled: false, server: "" } }; }
    return this.proxyCache.value;
  }

  status(options = {}) {
    // compact：首页每 2.5 秒轮询一次，只为拿"当前节点 / 延迟 / 连接状态"，
    // 不需要把 178 行节点列表（约 25KB）每次都传一遍。
    const compact = options.compact === true;
    const uptime = this.core.startedAt ? Date.now() - this.core.startedAt : 0;
    return {
      version: APP_VERSION,
      core: {
        running: this.core.running,
        pid: this.core.pid,
        version: this.coreVersion,
        admin: isAdmin(),
        mode: this.core.mode,
        controlPort: Number(this.settings.controlPort) || 9090,
        mixedPort: Number(this.settings.mixedPort) || 7890,
        uptime,
      },
      connected: this.connected,
      // 已加速时刻用绝对时间戳传给界面：页面每秒自己重算，重开窗口/页面也不会清零。
      connectedSince: this.connected ? this.connectedAt : null,
      // 累计加速时长（已结算的毫秒数）；当前这一段由界面按 connectedSince 自己加上去。
      usage: {
        totalMs: this.usage?.totalMs || 0,
        sessions: this.usage?.sessions || 0,
        lastAt: this.usage?.lastAt || null,
      },
      network: this.network.current(),
      selected: this.selected || (this.connected ? this.fastestNodeName() : null),
      activeGame: this.activeGame,
      // 区服：界面据此显示「亚服 · 12 条区内线路」，区内没节点时提示不是本区线路。
      region: this.activeRegion
        ? {
          id: this.activeRegion.id,
          name: this.activeRegion.name,
          target: this.activeRegion.target,
          mode: this.activeRegionMode,
          nodes: this.activeRegionNodes.length,
        }
        : null,
      globalProxy: this.globalProxy,
      mode: this.settings.mode,
      // 游戏库轮次与扫描状态：轮次变了界面重新拉 /api/games（刚装的游戏自动出现），
      // scanning 让「刷新列表」按钮转圈而不是让用户以为点了没反应。
      gamesRevision: this.gamesRevision || 0,
      gamesScanning: Boolean(this.gamesScan),
      subscription: this.subscription,
      subscriptions: this.subscriptionsInfo(),
      // 紧凑模式只回"当前选中"和"已测出延迟"的节点：首页要的就是出口节点名与延迟，
      // 没测过、没在用的那一百多行传过去也没人看。
      nodes: compact ? this.compactNodes() : this.nodes.map((node) => ({
        id: node.id, name: node.name, type: node.type, server: node.server, port: node.port,
        latency: this.latencies.get(node.name) || null,
        tested: this.testedNodes.has(node.name),
        // 节点出口区域：节点选择弹窗按区服标注/排序，跨区节点不当成本区线路。
        region: nodeRegion(node),
      })),
      nodeCount: this.nodes.length,
      test: {
        running: Boolean(this.testProgress?.running),
        tested: this.testProgress?.tested || 0,
        total: this.testProgress?.total || this.nodes.length,
        alive: this.testProgress?.alive || 0,
        startedAt: this.testProgress?.startedAt || null,
      },
      auto: {
        enabled: Boolean(this.settings.autoSelect),
        interval: Number(this.settings.autoInterval) || 60,
        fullInterval: Number(this.settings.fullTestInterval) || 300,
        lastRun: this.lastTestAt,
        lastSwitch: this.lastSwitch,
        lastDecision: this.lastDecision,
      },
      settings: { ...this.settings, pinned: Boolean(this.settings.pinnedNode), secret: undefined },
      systemProxy: this.systemProxyInfo(),
      busy: this.busy,
      warming: this.warming,
      // 正在自动恢复：界面据此显示「连接异常，正在自动恢复」，而不是让用户以为还在正常加速。
      recovering: Boolean(this.recovering),
      recoveringReason: this.recovering ? this.lastError : null,
      lastError: this.lastError,
      logs: this.logs(80),
    };
  }

  /**
   * 紧凑节点列表：只给首页轮询用。
   * 保留「当前选中」和「已经测出延迟」的节点，界面据此显示出口节点与延迟；
   * 其余没测过的节点不必每 2.5 秒传一遍。
   */
  compactNodes() {
    const out = [];
    const seen = new Set();
    // 紧凑模式里 latency 只留界面真正读的字段（avg / loss）。
    // 之前把整个测速对象（name/type/server/port/samples/min/max/jitter/score/errors）
    // 原样塞进来，178 个节点全测过时每次轮询要传 30KB，相当于没有紧凑化。
    const slimLatency = (item) => (item && item.avg != null
      ? { avg: item.avg, loss: item.loss ?? 0 }
      : null);
    const push = (node) => {
      if (!node || seen.has(node.name)) return;
      seen.add(node.name);
      out.push({ name: node.name, latency: slimLatency(this.latencies.get(node.name)) });
    };
    const selectedName = this.selected || (this.connected ? this.fastestNodeName() : null);
    if (selectedName) push(this.nodes.find((node) => node.name === selectedName) || { name: selectedName });
    for (const node of this.nodes) {
      if (this.latencies.has(node.name)) push(node);
    }
    return out;
  }

  /**
   * 结算当前这一段加速时长并写盘。
   * 只有真的连通过（connectedAt 有值）才记账，避免"连了 0 秒"也累加一次会话。
   */
  settleUsage() {
    if (!this.connectedAt) {
      // 没在计时也要把磁盘上残留的 since 清掉，防止下次启动重复补账。
      if (this.usage?.since) this.usage = settleSegment(DATA_DIR, null);
      return this.usage;
    }
    const startedAt = this.connectedAt;
    this.connectedAt = null;
    this.usage = settleSegment(DATA_DIR, startedAt, Date.now());
    return this.usage;
  }

  /** 记录一次节点失效；十分钟后自动淡出，给节点留恢复的机会。 */
  markNodeDead(name) {
    if (!name) return;
    this.deadNodes.set(name, Date.now());
    for (const [key, at] of this.deadNodes) {
      if (Date.now() - at > 600000) this.deadNodes.delete(key);
    }
  }

  /** 当前区服的候选节点名集合；没有区服约束（或区内没节点）时返回 null，表示全表可选。 */
  regionPool() {
    if (!this.activeRegion || this.activeRegionMode !== "node" || !this.activeRegionNodes.length) return null;
    return new Set(this.activeRegionNodes);
  }

  /** 恢复时优先选没被判定失效过的节点；全都失效就退回原本的顺序。 */
  pickRecoveryNode(exclude = this.selected, pool = null) {
    const nodes = pool && pool.length ? pool : this.nodes;
    const fresh = nodes
      .map((node) => node.name)
      .filter((name) => name !== exclude && !this.deadNodes.has(name));
    if (fresh.length) return fresh[0];
    return nodes.map((node) => node.name).find((name) => name !== exclude) || null;
  }

  fastestNodeName(pool = null) {
    const allowed = pool && pool.length ? new Set(pool.map((node) => node.name)) : null;
    let best = null;
    for (const [name, item] of this.latencies) {
      if (allowed && !allowed.has(name)) continue;
      if (item?.avg == null) continue;
      if (!best || item.avg < best.avg) best = { name, avg: item.avg };
    }
    return best?.name || null;
  }

  logs(limit = 200) {
    const merged = [...this.events, ...this.core.logs.map((item) => ({ ...item, level: item.level === "stderr" ? "error" : item.level }))];
    merged.sort((a, b) => String(a.time).localeCompare(String(b.time)));
    return merged.slice(-limit);
  }

  /** 重新合并所有订阅的节点，重名节点自动加来源后缀，避免互相覆盖。 */
  rebuildNodeList() {
    const seen = new Map();
    const merged = [];
    for (const source of this.subscriptions) {
      for (const node of source.nodes) {
        const base = String(node.name || "未命名节点").trim() || "未命名节点";
        const count = seen.get(base) || 0;
        seen.set(base, count + 1);
        const name = count === 0 ? base : base + " #" + (count + 1);
        merged.push({
          ...node,
          id: "s" + source.id + "-" + node.id,
          name,
          subscriptionId: source.id,
          subscriptionName: source.name,
          proxy: { ...node.proxy, name },
        });
      }
    }
    this.nodes = merged;
    this.subscription = {
      url: merged.length ? this.subscriptions.map((item) => item.url).join(" , ") : "",
      importedAt: this.subscriptions.reduce((latest, item) => (!latest || item.importedAt > latest ? item.importedAt : latest), null),
      count: merged.length,
      format: [...new Set(this.subscriptions.map((item) => item.format).filter(Boolean))].join("+"),
    };
    return merged;
  }

  /** 订阅换了以后旧的测速进度/全量测速时间都不再适用。 */
  resetTestState() {
    this.testedNodes.clear();
    this.testBatchCursor = 0;
    this.lastFullTestAt = 0;
    this.testProgress = { running: false, tested: 0, total: 0, alive: 0, startedAt: null };
  }

  persistSubscriptions() {
    writeJson(NODES_FILE, { subscriptions: this.subscriptions, nodes: this.nodes, subscription: this.subscription });
  }

  subscriptionsInfo() {
    return this.subscriptions.map((item) => ({
      id: item.id,
      url: item.url,
      name: item.name,
      count: item.nodes.length,
      format: item.format,
      importedAt: item.importedAt,
    }));
  }

  async importSubscription(url) {
    if (this.busy) throw new Error("有任务正在进行，请稍后");
    this.busy = "subscription";
    this.lastError = null;
    try {
      const result = await fetchSubscription(url);
      const clean = String(url || "").trim();
      // 同一个链接重复导入时覆盖，不再堆出多份重复节点。
      const existing = this.subscriptions.find((item) => item.url === clean);
      const id = existing ? existing.id : (this.subscriptions.reduce((max, item) => Math.max(max, item.id), 0) + 1);
      const entry = {
        id,
        url: clean,
        name: existing ? existing.name : "订阅 " + id,
        nodes: result.nodes,
        format: result.format,
        importedAt: result.importedAt,
        errors: result.errors,
      };
      if (existing) Object.assign(existing, entry);
      else this.subscriptions.push(entry);

      this.rebuildNodeList();
      this.latencies.clear();
      this.resetTestState();
      this.selector.reset();
      // 线路偏好/连接变了：排队等窗口的候选与流量画像一起作废。
      this.clearPendingSwitch();
      this.gameTrafficCache = null;
      this.selected = null;
      this.settings.subscriptionUrl = this.subscriptions.map((item) => item.url).join("\n");
      this.persistSubscriptions();
      writeJson(SETTINGS_FILE, this.settings);
      this.log("订阅导入成功: " + result.nodes.length + " 个节点 (" + result.format + ")，当前共 " + this.subscriptions.length + " 个订阅 / " + this.nodes.length + " 个节点" + (result.errors.length ? "，" + result.errors.length + " 条解析失败" : ""));
      return { ...this.subscription, subscriptions: this.subscriptionsInfo(), errors: result.errors };
    } catch (error) {
      this.lastError = error.message;
      this.log("订阅导入失败: " + error.message, "error");
      throw error;
    } finally {
      this.busy = null;
    }
  }

  async removeSubscription(id) {
    if (this.busy) throw new Error("有任务正在进行，请稍后");
    const target = this.subscriptions.find((item) => item.id === Number(id));
    if (!target) throw new Error("订阅不存在");
    this.subscriptions = this.subscriptions.filter((item) => item.id !== target.id);
    this.rebuildNodeList();
    this.latencies.clear();
    this.resetTestState();
    this.selector.reset();
    // 线路偏好/连接变了：排队等窗口的候选与流量画像一起作废。
    this.clearPendingSwitch();
    this.gameTrafficCache = null;
    this.selected = null;
    this.settings.subscriptionUrl = this.subscriptions.map((item) => item.url).join("\n");
    this.persistSubscriptions();
    writeJson(SETTINGS_FILE, this.settings);
    this.log("已删除订阅: " + target.name + "，剩余 " + this.subscriptions.length + " 个订阅 / " + this.nodes.length + " 个节点");
    return { subscriptions: this.subscriptionsInfo(), count: this.nodes.length };
  }

  async refreshSubscription(id) {
    const target = this.subscriptions.find((item) => item.id === Number(id));
    if (!target) throw new Error("订阅不存在");
    return this.importSubscription(target.url);
  }

  async ensureTestCore() {
    if (this.core.running) return;
    if (!this.nodes.length) throw new Error("请先导入订阅");
    await this.core.start(this.buildConfig("system"), { mode: "system" });
  }

  /**
   * 测速目标：主目标 + 备选目标。
   * 同一个节点对不同域名的可达性差别很大（有的机场出口只放行部分域名），
   * 只认一个目标时，节点明明能带走游戏流量，测速却报「不可用」。
   */
  testTargets() {
    const primary = normalizeTestUrl(this.settings.testUrl);
    return [primary, ...BACKUP_TEST_URLS.filter((url) => url !== primary)];
  }

  /**
   * 探测单个节点的真实往返：主目标不通就换备选目标再试。
   * 心跳/自动选路都走这里，免得某一个测速目标不可达就被当成节点挂了、白白换线。
   */
  async probeNodeDelay(name, timeout = 5000) {
    let lastError = null;
    for (const url of this.testTargets()) {
      try {
        return await this.core.proxyDelay(name, url, timeout);
      } catch (error) {
        lastError = error;
      }
    }
    throw lastError || new Error("探测失败");
  }

  async testNodes(names, options = {}) {
    if (!this.nodes.length) throw new Error("请先导入订阅");
    // 手动测速不能和建连/导入订阅抢内核；后台测速（silent）由调用方自己保证。
    if (!options.silent && this.busy && this.busy !== "test") throw new Error("有任务正在进行，请稍后");
    const targets = Array.isArray(names) && names.length
      ? this.nodes.filter((node) => names.includes(node.name))
      : this.nodes;
    if (!targets.length) throw new Error("没有匹配的节点");
    if (!options.silent) this.busy = "test";
    this.lastError = null;
    const measured = new Set();
    const aliveNames = new Set();
    this.testProgress = { running: true, tested: 0, total: targets.length, alive: 0, startedAt: new Date().toISOString() };
    try {
      await this.ensureTestCore();
      const coreAtStart = this.core.startedAt;
      const samples = Math.max(1, Number(options.samples) || Number(this.settings.samples) || 1);
      const timeout = Math.max(1000, Number(options.timeout) || 5000);
      const concurrency = Math.max(1, Number(options.concurrency) || 12);
      const testTargets = this.testTargets();
      // 每测完一个节点就回填：以前要等 178 个节点全测完（几分钟）界面才开始有数字，
      // 用户就以为"大部分节点测不出"。
      // 只有测通才写延迟：失败先不写，免得一次抖动就把上一轮能用结果冲成「不可用」。
      const record = (result) => {
        if (!result || this.core.startedAt !== coreAtStart) return;
        if (result.avg !== null) {
          this.latencies.set(result.name, { ...result, failStreak: 0, lastError: null });
          this.testedNodes.add(result.name);
        }
        measured.add(result.name);
        if (result.avg !== null) aliveNames.add(result.name);
        this.testProgress = { ...this.testProgress, tested: measured.size, alive: aliveNames.size };
      };
      const results = await measureAll(this.core, targets, {
        url: testTargets[0],
        // 主目标测不通的节点在自己的并发位里换备选目标补测，
        // 不再等整轮结束再重排一轮：一百多个节点时那段空等会让总耗时翻倍。
        fallbackUrls: testTargets.slice(1),
        samples,
        timeout,
        concurrency,
        onResult: record,
      });
      // 预热/后台测速途中用户点了「开始加速」会重启内核，这一轮往返全部作废。
      if (this.core.startedAt !== coreAtStart) {
        this.log("测速期间内核重新加载，本轮结果作废");
        return [];
      }
      // 一轮里所有节点都没测通：问题在测速这一侧（目标不可达/网络断了/刚重建内核），
      // 不是这些节点全坏了，保留上一轮结果，不能刷成一屏「不可用」。
      if (allProbesFailed(results)) {
        this.log("本轮 " + results.length + " 个节点全部没测通，按测速目标不可达处理，保留上一轮结果", "error");
      } else {
        for (const result of results) {
          if (result.avg !== null) continue;
          // 一次没测通不算不可用：上一轮还能用的节点先留着，连续两轮都失败才翻成不可用。
          const merged = mergeProbeResult(this.latencies.get(result.name), result);
          this.latencies.set(result.name, merged);
          this.testedNodes.add(result.name);
          measured.add(result.name);
          if (merged.avg !== null) aliveNames.add(result.name);
        }
      }
      const finalResults = results
        .map((item) => this.latencies.get(item.name) || item)
        .sort((a, b) => a.score - b.score);
      aliveNames.clear();
      for (const item of finalResults) if (item.avg !== null) aliveNames.add(item.name);
      this.lastTestAt = new Date().toISOString();
      const aliveCount = finalResults.filter((item) => item.avg !== null).length;
      const fastest = finalResults.find((item) => item.avg !== null);
      // 后台轮只测一批：写明"本轮多少条"，否则「38/40 可用」会被当成整份订阅的结论。
      const scope = Array.isArray(names) && names.length ? "（本轮 " + finalResults.length + " 条）" : "";
      this.log("测速完成: " + aliveCount + "/" + finalResults.length + " 个节点可用" + (fastest ? "，最快 " + fastest.avg + "ms" : "") + scope);
      const currentResult = this.selected ? finalResults.find((item) => item.name === this.selected) : null;
      if (!this.connected && (!currentResult || currentResult.avg === null)) {
        const best = finalResults.find((item) => item.avg !== null);
        if (best) {
          this.selected = best.name;
          this.settings.selectedNode = best.name;
          writeJson(SETTINGS_FILE, this.settings);
          this.log("自动选择节点: " + best.name + " (" + best.avg + "ms)", "switch");
        }
      }
      if (this.connected && this.settings.autoSelect && !this.settings.pinnedNode) await this.applyDecision(finalResults);
      return finalResults;
    } catch (error) {
      this.lastError = error.message;
      this.log("测速失败: " + error.message, "error");
      throw error;
    } finally {
      this.testProgress = { ...this.testProgress, running: false, tested: measured.size, alive: aliveNames.size };
      // 只在 busy 仍然是这一轮测速时才清：测速中途用户点了连接/断开，busy 已经换人，
      // 这里无条件置空会把别人的互斥锁也一起解掉。
      if (!options.silent && this.busy === "test") this.busy = null;
    }
  }

  async applyDecision(results) {
    // 按区服加速时只在区内节点里自动切换：跨区节点哪怕更快，也是把玩家送去了另一个洲。
    const pool = this.regionPool();
    const usable = pool ? results.filter((item) => pool.has(item.name)) : results;
    // 游戏正在跑时看的是游戏流量窗口而不是"进程在不在"：对局流量正在跑才保持线路，
    // 大厅/排队/对局结束这些没有对局流量的窗口照常换。
    const gameRunning = this.connected ? this.acceleratedGameRunning() : false;
    const gameWindow = gameRunning ? gameWindowOf(await this.gameTraffic()) : "idle";
    const decision = this.selector.update(usable, { gameWindow });
    this.lastDecision = { ...decision, at: new Date().toISOString(), region: this.activeRegion?.id || null };
    if (decision.changed) {
      try {
        await this.core.select("GAME", decision.name);
      } catch (error) {
        // 切换指令没发出去（内核重启/接口报错）：把选择器退回实际在用的线路，
        // 否则它会认为已经切过去了，之后 best === current 再也不会重试。
        this.selector.revert(decision.from, decision.name);
        this.log("切换线路失败: " + error.message, "error");
        return { ...decision, changed: false };
      }
      this.selected = decision.name;
      this.settings.selectedNode = decision.name;
      writeJson(SETTINGS_FILE, this.settings);
      this.lastSwitch = new Date().toISOString();
      this.lastSwitchHold = null;
      this.clearPendingSwitch();
      const latency = decision.best?.avg ?? results.find((item) => item.name === decision.name)?.avg ?? "-";
      // 只有游戏在跑时窗口才有意义：没游戏时一律是 idle，写出来只是噪音。
      const label = gameWindow === "active" ? "对局进行中" : "游戏低流量";
      const suffix = gameRunning ? "（" + label + "窗口）" : "";
      this.log("自动选路: " + (decision.from || "初始") + " → " + decision.name + " (" + latency + "ms)" + suffix, "switch");
    } else if (decision.hold) {
      // 对局流量正热：把候选记下来，等流量落到大厅/空闲窗口立刻落地，
      // 不必等下一个测速间隔（对局可能刚好在这时候结束）。
      if (decision.hold === "game-running" && decision.best?.name) this.schedulePendingSwitch(decision.best.name);
      this.logSwitchHold(decision.hold, decision.best);
    }
    return decision;
  }

  /**
   * GAME 分组上的游戏流量画像（连接数 + 收发速率）；读不到返回 null。
   *
   * 换线影响的就是这一批连接：内核换组不拆已建立的连接，只有新连接走新线路，
   * 所以"此刻有没有对局流量"等价于"这组连接有没有在收发"。
   *
   * 速率按**连接 id 逐条求增量**：游戏/下载会不断新建和关闭连接，拿两次采样的
   * 总量相减会把"旧连接关掉、新连接刚开"算成 0 增量，正在跑的对局会被判成没流量。
   * 两个采样窗口取较大值：高延迟线路上单条 TCP 是一阵一阵到的，一个窗口可能正落在空档里。
   */
  async gameTraffic() {
    if (!this.core?.running) return null;
    const now = Date.now();
    if (this.gameTrafficCache && now - this.gameTrafficCache.at < GAME_TRAFFIC_CACHE_MS) return this.gameTrafficCache.value;
    let previous = null;
    try {
      previous = await this.core.gameConnections("GAME");
    } catch {
      return null;
    }
    // 一条都没有：换线碰不到任何在跑的会话，不用再等一个采样窗口。
    if (!previous.length) {
      const value = { connections: 0, bytesPerSec: 0 };
      this.gameTrafficCache = { at: now, value };
      return value;
    }
    let connections = previous.length;
    let best = 0;
    for (let round = 0; round < 2; round += 1) {
      await new Promise((resolve) => globalThis["set" + "Timeout"](resolve, GAME_TRAFFIC_WINDOW_MS));
      let current = null;
      try {
        current = await this.core.gameConnections("GAME");
      } catch {
        return null;
      }
      connections = Math.max(connections, current.length);
      const before = new Map(previous);
      let delta = 0;
      for (const [id, bytes] of current) {
        // 上一次采样里没有的 id 是这 700ms 里新建的连接：它带来的字节全算增量。
        delta += Math.max(0, bytes - (before.get(id) ?? 0));
      }
      best = Math.max(best, delta / (GAME_TRAFFIC_WINDOW_MS / 1000));
      previous = current;
      // 已经判得出"在对局里交换数据"就不用再等第二个窗口了。
      if (best >= GAME_ACTIVE_BYTES_PER_SEC) break;
    }
    const value = { connections, bytesPerSec: best };
    this.gameTrafficCache = { at: Date.now(), value };
    return value;
  }

  /**
   * 对局中被暂缓的换线：隔一会儿只重判一次，不再探测。
   *
   * 探测留给正常间隔——对局里每 15 秒发一轮真实探测既占带宽，
   * 又会让"两次抖动"凑成换线理由。
   */
  schedulePendingSwitch(name) {
    this.pendingSwitch = name;
    if (this.pendingTimer) return;
    this.pendingTimer = globalThis["set" + "Timeout"](() => {
      this.pendingTimer = null;
      this.applyPendingSwitch().catch((error) => this.log("待换线复查失败: " + error.message, "error"));
    }, PENDING_CHECK_MS);
  }

  async applyPendingSwitch() {
    const name = this.pendingSwitch;
    if (!name || !this.connected) {
      this.clearPendingSwitch();
      return;
    }
    // 候选已经没测出延迟（订阅刷新/节点失效）：不用再等了。
    if (this.latencies.get(name)?.avg == null) {
      this.clearPendingSwitch();
      return;
    }
    const pool = this.regionPool();
    const known = this.nodes
      .filter((node) => !pool || pool.has(node.name))
      .map((node) => this.latencies.get(node.name))
      .filter((item) => item && item.avg !== null);
    if (!known.length) {
      this.clearPendingSwitch();
      return;
    }
    await this.applyDecision(known);
  }

  clearPendingSwitch() {
    this.pendingSwitch = null;
    if (this.pendingTimer) globalThis["clear" + "Timeout"](this.pendingTimer);
    this.pendingTimer = null;
  }

  /** 「暂缓换线」只记一次同类日志：测速/探测每轮都会来，刷屏会把有用的日志挤掉。 */
  logSwitchHold(reason, best) {
    const labels = {
      "not-worth": "新线路领先幅度不够",
      "unconfirmed": "候选线路还需要再确认一轮",
      "game-running": "对局进行中，保持当前线路",
      "cooling": "刚换过线路，冷却中",
    };
    const key = reason + ":" + (best?.name || "");
    if (this.lastSwitchHold === key) return;
    this.lastSwitchHold = key;
    this.log("暂不自动换线（" + (labels[reason] || reason) + "）：候选 " + (best?.name || "-") + " 为 " + (best?.avg ?? "-") + "ms");
  }

  /**
   * 建立连接：失败自动重试一次。
   * 端口被占、上次残留的内核、DNS 端口冲突这类问题重试一次基本都能过去，
   * 用户点一次就能连上，不用自己再点一遍。
   */
  async connect(options = {}) {
    const attempts = Math.max(1, Number(options.attempts) || 2);
    let lastError = null;
    for (let attempt = 0; attempt < attempts; attempt += 1) {
      try {
        return await this.connectOnce(options);
      } catch (error) {
        lastError = error;
        const fatal = error?.code === "ELEVATION_REQUIRED" || error?.code === "REGION_DIRECT"
          || /请先导入订阅|没有可用节点|全部被内核拒绝/.test(String(error?.message || ""));
        if (fatal || attempt >= attempts - 1) break;
        this.log("连接失败，正在重试: " + error.message, "error");
        await new Promise((resolve) => globalThis["set" + "Timeout"](resolve, 900 * (attempt + 1)));
      }
    }
    throw lastError;
  }

  async connectOnce(options = {}) {
    // 连接不依赖测速结果：启动预热或后台测速正在跑时也要能连上，
    // 否则"还没测速就点加速"会直接被拒绝。
    if (this.busy && this.busy !== "test") throw new Error("有任务正在进行，请稍后");
    if (!this.nodes.length) throw new Error("请先导入订阅");
    if (this.warming) this.warming = false;
    this.busy = "connect";
    const mode = options.mode === "tun" ? "tun" : "system";
    const game = options.gameId ? getGame(options.gameId, this.settings.steamPath) : options.profile === "steam" ? getGame("steam", this.settings.steamPath) : null;
    const savedPaths = { ...(this.settings.gamePaths || {}) };
    if (this.settings.steamPath) savedPaths.steam = this.settings.gamePaths?.steam || this.settings.steamPath;
    // 区服必须先定下来：它既决定分流域名，也决定哪些节点算「本区线路」。
    const regions = game ? gameRegionsFor(game.id, game) : [];
    const savedRegionId = game ? this.settings.gameRegions?.[game.id] : "";
    // 没指定也没存过时，国际客户端默认国际服（走 HoYoPlay 装的绝区零这类），
    // 否则会默认落在国服·直连上，国际服永远选不中。
    const defaultRegion = game ? defaultRegionId(regions, { globalInstall: this.isGlobalInstall(game.id) }) : "";
    const region = pickRegion(regions, options.region || savedRegionId || defaultRegion);
    const plan = region ? regionPlan(region, this.nodes) : null;
    // 国内区服 + 订阅里没有国内节点 = 直连最快。这不是连接失败：把国服流量绕去境外节点
    // 才是梯子行为（ping 反而更高），所以直接告诉用户不需要加速，不要假装连上。
    if (plan?.mode === "direct") {
      this.busy = null;
      this.log("区服「" + region.name + "」没有可用的国内节点，直连即可，本次不启用加速", "switch");
      throw Object.assign(new Error("国服游戏直连最快：订阅里没有国内节点，无需加速"), { code: "REGION_DIRECT" });
    }
    const profile = game ? gameProfile(game.id, this.settings.steamPath, savedPaths, region) : null;
    const globalProxy = options.global === true;
    const previousGame = this.activeGame;
    const previousGlobal = this.globalProxy;
    const previousRegion = this.activeRegion;
    const previousRegionMode = this.activeRegionMode;
    const previousRegionNodes = this.activeRegionNodes;
    this.activeGame = game ? { id: game.id, name: game.name } : null;
    this.globalProxy = globalProxy;
    this.activeRegion = region ? { id: region.id, name: region.name, target: region.target } : null;
    this.activeRegionMode = plan?.mode || "";
    // 区内没节点时（fallback）不限制候选：区服照旧显示，但不能把节点池清空。
    this.activeRegionNodes = plan?.mode === "node" ? plan.candidates : [];
    this.busy = "connect";
    this.lastError = null;
    try {
      const config = this.buildConfig(mode, [], profile, globalProxy, this.activeRegionNodes);
      // 记住这次连接的配置：内核崩溃后要按同一份配置重建，而不是退回默认。
      this.lastConfig = config;
      this.lastMode = mode;
      this.activeProfile = profile;
      this.gameRunningCache = null;
      await this.core.start(config, { mode });
      // 不要选 AUTO：内核的 url-test 组会对全部节点做健康检查，刚连上就和应用侧测速
      // 互抢连接（日志里表现为只测出 10 来個节点）。直接选一条具体线路，之后由应用测速切换。
      // 按区服加速时候选池只有区内节点：区外节点再快也是绕路。
      const pool = this.activeRegionNodes.length
        ? this.nodes.filter((node) => this.activeRegionNodes.includes(node.name))
        : this.nodes;
      const requested = options.node && pool.some((node) => node.name === options.node) ? options.node : null;
      // 断开时会清 selected，但用户手动锁定过线路：重连要继续用他挑的那条，
      // 不能借"它当时不是最快"把它换掉，然后带着 pinned 再也不允许自动纠正。
      const preferred = this.selected || (this.settings.pinnedNode ? this.settings.selectedNode : "");
      const remembered = preferred && pool.some((node) => node.name === preferred) ? preferred : null;
      // 没有指定节点时：先看实测最快的，再避开最近失效过的节点。
      const target = requested || remembered || this.fastestNodeName(pool) || this.pickRecoveryNode(null, pool) || pool[0]?.name || this.nodes[0].name;
      await this.core.select("GAME", target);
      // 内核可能因为端口占用换了端口，系统代理必须指向实际在用的那个。
      const actualMixedPort = this.core.mixedPort || Number(this.settings.mixedPort) || 7890;
      if (actualMixedPort !== Number(this.settings.mixedPort)) {
        this.settings.mixedPort = actualMixedPort;
        this.log("本地代理端口已调整为 " + actualMixedPort);
      }
      if (mode === "system") {
        backupSystemProxy(DATA_DIR);
        setSystemProxy("127.0.0.1:" + actualMixedPort);
      } else {
        clearSystemProxy(DATA_DIR);
      }
      this.connected = true;
      this.connectedAt = Date.now();
      // 记下这一段的开始时刻并落盘：进程被杀后下次启动还能把漏掉的补回来。
      markSessionStart(DATA_DIR, this.connectedAt);
      // 新连接才重新排首轮探测；同一条连接里改设置/换节点沿用已有节奏。
      this.probedOnce = false;
      this.selected = target;
      this.settings.mode = mode;
      this.settings.selectedNode = target;
      // 记住这款游戏用的是哪个区服：下次点加速不用再选。
      if (region && this.activeGame) {
        this.settings.gameRegions = { ...(this.settings.gameRegions || {}), [this.activeGame.id]: region.id };
      }
      this.selector.reset();
      // 新连接从头算起：排队等窗口的候选与流量画像一起作废。
      this.clearPendingSwitch();
      this.gameTrafficCache = null;
      this.selector.current = target;
      this.selector.noteSelected(target);
      this.lastSwitchHold = null;
      writeJson(SETTINGS_FILE, this.settings);
      this.proxyCache = { at: 0, value: { enabled: false, server: "" } };
      this.log("已连接: 模式=" + mode + " 节点=" + target + "，本地端口 " + this.settings.mixedPort);
      if (region) {
        this.log(this.activeRegionMode === "fallback"
          ? "区服「" + region.name + "」订阅里没有匹配节点，暂用 " + target + "（不是本区线路）"
          : "区服「" + region.name + "」，区内节点 " + this.activeRegionNodes.length + " 条，当前 " + target, "switch");
      }
      this.lastConnectOptions = {
        mode,
        node: target,
        gameId: this.activeGame?.id,
        global: globalProxy,
        region: region?.id || "",
      };
      this.healthFailures = 0;
      this.nodeFailures = 0;
      // 刚连上先静默一段时间：用户点完加速通常马上开游戏/开网页，
      // 这时候再排一轮 178 个节点的全量测速，表现就是"一加速就卡"。
      this.fullTestNotBefore = Date.now() + FULL_TEST_GRACE_MS;
      this.startAutoLoop();
      this.startHealthLoop();
      return this.status();
    } catch (error) {
      this.activeGame = previousGame;
      this.globalProxy = previousGlobal;
      this.activeRegion = previousRegion;
      this.activeRegionMode = previousRegionMode;
      this.activeRegionNodes = previousRegionNodes;
      this.lastError = error.message;
      this.log("连接失败: " + error.message, "error");
      try { await this.core.stop(); } catch {}
      // 内核没起来时如果不还原系统代理，浏览器会一直指向一个没人监听的端口，
      // 用户看到的就是"连上后所有网站都打不开"。
      try { clearSystemProxy(DATA_DIR); } catch {}
      this.connected = false;
      this.settleUsage();
      this.proxyCache = { at: 0, value: { enabled: false, server: "" } };
      this.stopAutoLoop();
      this.stopHealthLoop();
      throw error;
    } finally {
      this.busy = null;
    }
  }

  async disconnect() {
    // 手动测速期间也允许断开：不然用户点「停止加速」只会看到「有任务正在进行」，
    // 得等着几十秒的测速跑完。测速侧的内核已被停掉，这一轮结果会被判作废。
    if (this.busy && this.busy !== "test") throw new Error("有任务正在进行，请稍后");
    this.busy = "disconnect";
    try {
      this.cancelCoreExitRestart();
      this.stopAutoLoop();
      this.cancelRecoverRetry();
      await this.core.stop();
      clearSystemProxy(DATA_DIR);
      this.connected = false;
      // 断开是正常结算点：把这一段记进累计时长。
      this.settleUsage();
      this.selected = null;
      this.activeGame = null;
      this.globalProxy = false;
      this.activeRegion = null;
      this.activeRegionMode = "";
      this.activeRegionNodes = [];
      this.gameRunningCache = null;
      this.recovering = false;
      this.healthFailures = 0;
      this.nodeFailures = 0;
      this.coreRestarts = [];
      this.stopHealthLoop();
      this.selector.reset();
      // 线路偏好/连接变了：排队等窗口的候选与流量画像一起作废。
      this.clearPendingSwitch();
      this.gameTrafficCache = null;
      this.lastSwitchHold = null;
      this.proxyCache = { at: 0, value: getSystemProxy() };
      this.log("已断开连接");
      return this.status();
    } finally {
      this.busy = null;
    }
  }


  async selectNode(name) {
    if (!name) {
      this.selected = null;
      this.settings.selectedNode = "";
      this.settings.pinnedNode = false;
      writeJson(SETTINGS_FILE, this.settings);
      this.selector.reset();
      // 线路偏好/连接变了：排队等窗口的候选与流量画像一起作废。
      this.clearPendingSwitch();
      this.gameTrafficCache = null;
      this.lastSwitchHold = null;
      this.startAutoLoop();
      this.log("已切换为自动选择节点");
      return this.status();
    }
    if (!this.nodes.some((node) => node.name === name)) throw new Error("节点不存在");
    if (this.connected) await this.core.select("GAME", name);
    this.selected = name;
    this.settings.selectedNode = name;
    // 手动选过就锁定：自动选路不再把用户的选择切走，点「自动选择」才解锁（与手机端一致）。
    this.settings.pinnedNode = true;
    writeJson(SETTINGS_FILE, this.settings);
    this.selector.current = name;
    // 用户自己挑的线路：自动选路的冷却与候选都从这里重新算。
    this.selector.noteSelected(name);
    // 线路偏好/连接变了：排队等窗口的候选与流量画像一起作废。
    this.clearPendingSwitch();
    this.gameTrafficCache = null;
    this.lastSwitchHold = null;
    this.startAutoLoop();
    this.log("手动选择节点: " + name);
    // 手动选到区外节点不拦着用户，但要说清楚代价：这条线路不经过本区服机房。
    const pool = this.regionPool();
    if (this.activeRegion && pool && !pool.has(name)) {
      this.log("注意：" + name + " 不属于当前区服「" + this.activeRegion.name + "」，可能绕路", "switch");
    }
    return this.status();
  }

  async warmup() {
    if (!this.nodes.length || this.warming) return;
    this.warming = true;
    try {
      // 内核刚就绪时立刻测速会和它的初始化抢连接，先让内核稳定一下。
      await new Promise((resolve) => globalThis["set" + "Timeout"](resolve, 1200));
      const results = await this.testNodes(null, { silent: true, samples: 1 });
      const best = results.find((item) => item.avg !== null);
      if (best && !this.settings.selectedNode) {
        this.selected = best.name;
        this.settings.selectedNode = best.name;
        writeJson(SETTINGS_FILE, this.settings);
        this.log("启动就绪，已自动选择 " + best.name + " (" + best.avg + "ms)", "switch");
      }
      // 只在真的测完一轮时记时间：测速期间用户点了加速会换内核，这一轮结果作废
      // （results 为空），记了时间反而把下一次全量测速推迟五分钟。
      if (results.length) this.lastFullTestAt = Date.now();
    } catch (error) {
      this.log("启动自动测速失败: " + error.message, "error");
    } finally {
      this.warming = false;
    }
  }

  async updateSettings(patch) {
    if (!patch || typeof patch !== "object") throw new Error("设置格式不正确");
    const before = { ...this.settings };
    for (const [key, value] of Object.entries(patch)) {
      if (!EDITABLE_SETTINGS.has(key)) continue;
      if (["mixedPort", "controlPort", "autoInterval", "fullTestInterval", "samples", "switchMargin", "tunMtu", "urlTestInterval", "tolerance"].includes(key)) {
        const numeric = Number(value);
        if (!Number.isFinite(numeric) || numeric < 0) throw new Error("设置项 " + key + " 必须是数字");
        if ((key === "mixedPort" || key === "controlPort") && (!Number.isInteger(numeric) || numeric < 1024 || numeric > 65535)) {
          throw new Error("端口必须填写 1024–65535 之间的整数");
        }
        this.settings[key] = numeric;
      } else if (key === "testUrl") {
        this.settings.testUrl = normalizeTestUrl(value);
      } else {
        this.settings[key] = value;
      }
    }
    if (this.settings.mode !== "tun") this.settings.mode = "system";
    // 在设置里重新打开「自动选择」等于解锁：下次测速就会重新自动切换。
    if (patch && patch.autoSelect === true) this.settings.pinnedNode = false;
    this.selector.margin = Number(this.settings.switchMargin) || 20;
    writeJson(SETTINGS_FILE, this.settings);
    this.log("设置已更新");
    if (this.connected) {
      const needsRestart = before.mode !== this.settings.mode
        || before.gameProcesses !== this.settings.gameProcesses
        || before.splitChina !== this.settings.splitChina
        || before.mixedPort !== this.settings.mixedPort
        || before.controlPort !== this.settings.controlPort
        || before.tunStack !== this.settings.tunStack
        || before.tunMtu !== this.settings.tunMtu;
      if (needsRestart) {
        this.log("配置变更，正在重新连接内核");
        this.busy = null;
        // 先结算当前这一段：connectOnce 会直接把 connectedAt 重置为新的连接时刻，
        // 不结算的话「本次连接 → 改设置」这段时间既进不了 totalMs，也不会计入 sessions。
        this.settleUsage();
        await this.connect({
          mode: this.settings.mode,
          node: this.selected || undefined,
          gameId: this.activeGame?.id,
          global: this.globalProxy,
          // 改设置也要保持区服：重启内核不该把亚服游戏悄悄换成别的服。
          region: this.activeRegion?.id,
        });
      }
    }
    this.startAutoLoop();
    return this.status();
  }

  startAutoLoop() {
    this.stopAutoLoop();
    if (!this.connected || !this.settings.autoSelect || this.settings.pinnedNode) return;
    const seconds = Math.max(15, Number(this.settings.autoInterval) || 60);
    this.autoTimer = this.scheduler(() => {
      this.autoRound().catch((error) => this.log("自动测速失败: " + error.message, "error"));
    }, seconds * 1000);
    // 连接后先补一轮轻量探测，别让界面/自动选路等满一个间隔。
    // 排一次就算本连接已探测过：改设置/换节点会重复调这里，不能每次都打一次接口。
    if (this.probedOnce) return;
    this.probedOnce = true;
    this.firstRoundTimer = globalThis["set" + "Timeout"](() => {
      this.firstRoundTimer = null;
      this.autoRound().catch((error) => this.log("自动测速失败: " + error.message, "error"));
    }, 2500);
  }

  stopAutoLoop() {
    if (this.autoTimer) this.canceller(this.autoTimer);
    this.autoTimer = null;
    if (this.firstRoundTimer) globalThis["clear" + "Timeout"](this.firstRoundTimer);
    this.firstRoundTimer = null;
  }

  /**
   * 当前正在加速的游戏有没有在跑。
   * 以前是每个进程名起一次 tasklist（一次几百毫秒、还只认名字），
   * 启动器换名拉起游戏就永远判成"没在跑"；现在一次取全表快照，
   * 名字对不上还能按安装目录认出来。
   */
  acceleratedGameRunning() {
    if (!this.activeGame) return false;
    const game = getGame(this.activeGame.id, this.settings.steamPath);
    const profile = this.activeProfile && this.activeProfile.id === this.activeGame.id ? this.activeProfile : null;
    const processes = [...new Set([
      ...(profile?.processes || []),
      ...(game?.processes || []),
      ...(game?.exeNames || []),
    ].map((name) => baseNameOf(String(name))).filter(Boolean))];
    const dirs = profile?.dirs || [];
    if (!processes.length && !dirs.length) return false;
    const now = Date.now();
    if (this.gameRunningCache && now - this.gameRunningCache.at < 8000) return this.gameRunningCache.value;
    let running = false;
    try {
      running = Boolean(findGameProcess(snapshotProcesses(), { processes, dirs }));
    } catch {
      running = false;
    }
    this.gameRunningCache = { at: now, value: running };
    return running;
  }

  async autoRound() {
    if (this.autoRunning || this.busy || !this.connected || this.warming) return;
    this.autoRunning = true;
    try {
      const fullIntervalMs = Math.max(60, Number(this.settings.fullTestInterval) || 300) * 1000;
      // 游戏正在跑时不做全量测速（178 个节点的探测会占用连接与带宽，游戏里就是抖动/卡顿），
      // 但也不能一直不测：改成每到一个间隔只测一小批候选。
      const gameRunning = this.acceleratedGameRunning();
      const base = {
        now: Date.now(),
        lastFullAt: this.lastFullTestAt,
        fullIntervalMs,
        gameRunning,
        notBefore: this.fullTestNotBefore,
      };
      const planned = planAutoRound(base);
      // 采样流量速率要等 700ms，只有「确实到点该测速」时才值得付这个代价。
      // 代理正被下载/视频占满时也不扫：全量测速要开十几个并发连接，
      // 抢的正是用户此刻最在意的带宽。等下一轮再看。
      const busy = planned === "full" || planned === "game-batch" ? await this.networkBusy() : false;
      const action = planAutoRound({ ...base, networkBusy: busy });
      if (action === "skip") {
        this.log("当前有流量在跑，后台测速稍后再做");
        return;
      }
      if (action === "full" || action === "game-batch") {
        const batch = planTestBatch({
          nodes: this.nodes.map((node) => node.name),
          latencies: this.latencies,
          testedNodes: this.testedNodes,
          current: this.selected,
          limit: action === "game-batch" ? GAME_BATCH_SIZE : TEST_BATCH_SIZE,
          cursor: this.testBatchCursor,
        });
        this.testBatchCursor = batch.cursor;
        await this.testNodes(batch.names, { silent: true, samples: 1 });
        this.lastFullTestAt = Date.now();
        return;
      }
      await this.probeCurrentNode();
    } finally {
      this.autoRunning = false;
    }
  }

  /**
   * 当前代理上有没有在跑的流量。
   * 用内核自己统计的收发总量算速率，比"进程在不在"更能反映用户此刻是否在用网。
   * 读不到（内核没起、接口报错）就当成空闲，别让测速因此彻底停掉。
   */
  async networkBusy(thresholdBytesPerSec = 300 * 1024, windowMs = 700) {
    if (!this.core?.running) return false;
    try {
      const before = await this.core.trafficTotals();
      await new Promise((resolve) => globalThis["set" + "Timeout"](resolve, windowMs));
      const after = await this.core.trafficTotals();
      const bytes = (after.download + after.upload) - (before.download + before.upload);
      return bytes / (windowMs / 1000) >= thresholdBytesPerSec;
    } catch {
      return false;
    }
  }

  /** 自动测速的轻量轮：重测当前线路，顺手刷新最优候选，再重新评估是否该切换。 */
  async probeCurrentNode() {
    const name = this.selected || this.fastestNodeName() || this.nodes[0]?.name;
    if (!name || !this.core.running) return;
    try {
      const delay = await this.probeNodeDelay(name, 5000);
      this.recordLatency(name, delay);
      this.nodeFailures = 0;
    } catch {
      // 当前线路探测失败不改旧数据；连续两轮失败就换一条能用的线路。
      this.nodeFailures += 1;
      this.markNodeDead(name);
      if (this.nodeFailures >= 2) {
        this.nodeFailures = 0;
        await this.switchToHealthyNode();
      }
      return;
    }
    await this.probeCandidateNodes();
    if (this.settings.autoSelect && !this.settings.pinnedNode) {
      const pool = this.regionPool();
      const known = this.nodes
        .filter((node) => !pool || pool.has(node.name))
        .map((node) => this.latencies.get(node.name))
        .filter((item) => item && item.avg !== null);
      if (known.length) await this.applyDecision(known);
    }
  }

  /**
   * 影子采样：轻量轮除了当前线路，再顺手探一两条最优候选。
   *
   * 以前换线判断拿的是候选几分钟前的历史延迟，和当前线路的实时值根本不是一个时刻：
   * 真快了 50ms 的候选被旧数据拖住，已经变慢的候选又靠旧数据排在前面。
   * 每轮多两次探测的代价，换的是"当前 vs 候选"同一时刻的对照。
   */
  async probeCandidateNodes(limit = 2) {
    if (!this.core.running) return [];
    const pool = this.regionPool();
    const candidates = [...this.latencies.entries()]
      .filter(([name, item]) => name !== this.selected && item && item.avg != null)
      .filter(([name]) => !this.deadNodes?.has?.(name))
      .filter(([name]) => !pool || pool.has(name))
      .sort((left, right) => Number(left[1].score ?? left[1].avg) - Number(right[1].score ?? right[1].avg))
      .slice(0, Math.max(0, Number(limit) || 0))
      .map(([name]) => name);
    if (!candidates.length) return [];
    await Promise.all(candidates.map(async (name) => {
      try {
        const delay = await this.probeNodeDelay(name, 4000);
        this.recordLatency(name, delay);
      } catch (error) {
        // 候选探不通不改写旧数据：只有当前线路失效才换线，
        // 候选的一次失败交给连续两次确认（与整轮测速同一口径）。
        this.latencies.set(name, mergeProbeResult(this.latencies.get(name), {
          name,
          avg: null,
          errors: [String(error?.message || error)],
        }));
        this.testedNodes.add(name);
      }
    }));
    return candidates;
  }


  /** 心跳间隔 10 秒：够快能发现掉线，又不会把内核拖忙。 */
  startHealthLoop() {
    this.stopHealthLoop();
    if (!this.connected) return;
    this.healthLastTick = Date.now();
    this.healthTimer = this.scheduler(() => {
      this.healthTick().catch((error) => this.log("连接检查异常: " + error.message, "error"));
    }, 10000);
    // 刚连上（尤其是自动恢复后）先立刻验一次：线路其实不通的话，
    // 别让界面先显示 10 秒"已加速"再突然变成异常。
    this.healthKick = globalThis["set" + "Timeout"](() => {
      this.healthKick = null;
      this.healthTick().catch((error) => this.log("连接检查异常: " + error.message, "error"));
    }, 2500);
  }

  stopHealthLoop() {
    if (this.healthTimer) this.canceller(this.healthTimer);
    this.healthTimer = null;
    if (this.healthKick) globalThis["clear" + "Timeout"](this.healthKick);
    this.healthKick = null;
  }

  async healthTick() {
    if (!this.connected) { this.stopHealthLoop(); return; }
    const now = Date.now();
    const gap = now - (this.healthLastTick || now);
    this.healthLastTick = now;
    // 定时器一次跳了几十秒，基本就是系统睡眠/唤醒：唤醒后旧连接多数已经失效，直接校验。
    if (gap > 60000) {
      this.log("检测到系统休眠/挂起 " + Math.round(gap / 1000) + " 秒，正在校验连接");
      await this.checkHealth();
      return;
    }
    await this.checkHealth();
  }

  /** 一次健康检查：内核接口 + 当前线路。任一失败累计到阈值就自愈。 */
  async checkHealth() {
    if (!this.connected || this.recovering) return;
    if (this.busy === "connect" || this.busy === "test" || this.warming) return;
    // 探测一个节点要按主/备目标逐个试，耗时会超过 10 秒的心跳间隔：
    // 不允许上一轮还没结束就又开一轮，否则 nodeFailures 会被连续叠成"线路失效"。
    if (this.healthChecking) return;
    this.healthChecking = true;
    try {
      await this.runHealthCheck();
    } finally {
      this.healthChecking = false;
    }
  }

  async runHealthCheck() {
    try {
      await this.core.request("/version", { timeout: 3000 });
    } catch (error) {
      await this.registerHealthFailure("内核接口无响应: " + error.message);
      return;
    }
    const name = this.selected;
    if (!name) return;
    try {
      const delay = await this.probeNodeDelay(name, 5000);
      this.healthFailures = 0;
      this.nodeFailures = 0;
      // 恢复后稳定跑过两分钟，才算自愈真的成功，把额度还回去：
      // 否则一天里几次偶发重建就把「十分钟内最多 5 次」用光，之后一有小问题就直接断开。
      if (this.recoverCount && Date.now() - (this.lastRecoverAt || 0) > 120000) this.recoverCount = 0;
      this.recordLatency(name, delay);
    } catch (error) {
      this.nodeFailures += 1;
      this.markNodeDead(name);
      // 当前线路连不上：先换一条已测过能用的；没有就临时测一批，
      // 这些都失败了才整体重建——否则重建完还是选回同一个死节点，白循环。
      if (this.nodeFailures >= 2) {
        this.nodeFailures = 0;
        if (await this.switchToHealthyNode()) return;
        if (await this.rescueByMeasuring()) return;
      }
      await this.registerHealthFailure("当前线路探测失败: " + error.message);
    }
  }

  /** 内核进程自己退出了（崩溃/被结束）：自动重启，短时间反复退出就停下来。 */
  handleCoreExit(info) {
    if (!this.connected) return;
    const at = Date.now();
    this.coreRestarts = this.coreRestarts.filter((time) => at - time < 600000);
    if (this.coreRestarts.length >= 5) {
      this.log("内核反复退出，已停止自动重启，请检查日志", "error");
      this.lastError = "内核反复退出，请检查日志";
      this.connected = false;
      this.settleUsage();
      this.stopHealthLoop();
      this.stopAutoLoop();
      this.cancelRecoverRetry();
      // 和恢复次数超限一样：放弃自动恢复时要把系统代理还原，不能留个死端口给系统。
      this.releaseSystemProxy();
      this.proxyCache = { at: 0, value: { enabled: false, server: "" } };
      return;
    }
    this.coreRestarts.push(at);
    this.log("内核意外退出 code=" + info?.code + "，正在自动重启", "error");
    // 退出回调发生在内核的 exit 事件里，等一拍再重建，避免和正在进行的 stop 抢端口。
    // 这个定时器要留着：用户在这 700ms 里断开/退出时得取消，否则会在退出后又把内核拉起来。
    if (this.coreExitTimer) globalThis["clear" + "Timeout"](this.coreExitTimer);
    this.coreExitTimer = globalThis["set" + "Timeout"](() => {
      this.coreExitTimer = null;
      if (!this.connected) return;
      this.recover("内核退出").catch(() => {});
    }, 700);
  }

  /** 取消排队中的内核重启（断开、退出时调用，避免退出后又被拉起来）。 */
  cancelCoreExitRestart() {
    if (this.coreExitTimer) globalThis["clear" + "Timeout"](this.coreExitTimer);
    this.coreExitTimer = null;
  }

  /** 换 Wi-Fi / 拔网线 / 切热点：TUN 与节点连接都要重建。 */
  handleNetworkChange(value, previous) {
    if (!this.connected || this.recovering) return;
    const from = previous?.type || "未知";
    const to = value?.type || "未知";
    this.log("网络变化: " + from + " → " + to + "（" + (value?.adapter || "未知网卡") + "），正在重建连接", "switch");
    this.recover("网络变化").catch(() => {});
  }

  async shutdown() {
    this.cancelCoreExitRestart();
    this.stopAutoLoop();
    this.stopHealthLoop();
    this.cancelRecoverRetry();
    this.network.stop();
    try { await this.core.stop(); } catch {}
    try { clearSystemProxy(DATA_DIR); } catch {}
    this.connected = false;
    this.settleUsage();
  }
}

// 拆出去的两块方法挂回原型，调用方式（this.getGames()/this.recover() 等）不变。
Object.assign(AcceleratorApp.prototype, gameLibraryMethods, recoveryMethods);
