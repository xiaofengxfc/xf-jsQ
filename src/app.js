import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { PROJECT_ROOT, MihomoCore, corePath, isAdmin } from "./core.js";
import { fetchSubscription } from "./subscription.js";
import { buildMihomoConfig, renderMihomoConfig } from "./config.js";
import { measureAll, AutoSelector } from "./latency.js";
import { backupSystemProxy, clearSystemProxy, getSystemProxy, setSystemProxy } from "./systemproxy.js";
import { browseForExecutable, findSteamApp, launchSteam, launchSteamGame, resolveSteamRoot, steamInfo } from "./steam.js";
import { detectAllGames, detectGame, gameBrowseFilter, gameProfile, getGame, launchGame, validateGamePath } from "./games.js";
import { NetworkMonitor } from "./network.js";
import { snapshotProcesses, findGameProcess } from "./processes.js";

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
  tunMtu: 1500,
  urlTestInterval: 300,
  tolerance: 30,
};

/**
 * 自动测速的调度：游戏正在跑时不做全量扫描（只探当前线路）；
 * 否则按 fullTestInterval 定期全量扫一次，中间只做轻量探测。
 * 抽成纯函数是为了能用单测锁住"不再每 60 秒全量测 178 个节点"。
 */
export function shouldRunFullTest({ now, lastFullAt, fullIntervalMs, gameRunning }) {
  if (gameRunning) return false;
  const interval = Math.max(60000, Number(fullIntervalMs) || 300000);
  return Number(now) - Number(lastFullAt || 0) >= interval;
}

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
    this.settings = { ...DEFAULT_SETTINGS, ...readJson(SETTINGS_FILE, {}) };
    const cached = readJson(NODES_FILE, null);
    // 兼容老数据：以前只存一个节点数组，升级后把它当成"订阅 1"继续用。
    this.subscriptions = Array.isArray(cached?.subscriptions) && cached.subscriptions.length
      ? cached.subscriptions
      : (Array.isArray(cached?.nodes) && cached.nodes.length
        ? [{
          id: 1,
          url: this.settings.subscriptionUrl || "",
          name: "订阅 1",
          nodes: cached.nodes.map((node) => ({ ...node, proxy: { ...node.proxy, name: node.name } })),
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
    this.globalProxy = false;
    this.steamCache = null;
    this.gamesCache = null;
    this.connected = false;
    // 连接成功那一刻；「已加速」按它算，不能拿内核进程启动时间顶替（换线路/改设置都会重启内核）。
    this.connectedAt = null;
    this.network = new NetworkMonitor();
    this.network.start();
    this.busy = null;
    this.lastError = null;
    this.lastTestAt = null;
    this.lastSwitch = null;
    this.lastDecision = null;
    this.autoTimer = null;
    this.firstRoundTimer = null;
    this.autoRunning = false;
    this.testProgress = { running: false, tested: 0, total: 0, alive: 0, startedAt: null };
    this.testedNodes = new Set();
    this.lastFullTestAt = 0;
    this.gameRunningCache = null;
    this.proxyCache = { at: 0, value: getSystemProxy() };
    this.coreVersion = this.detectCoreVersion();
    this.scheduler = globalThis["set" + "Interval"];
    this.canceller = globalThis["clear" + "Interval"];
    // 连接自愈状态：心跳、内核监护、网络变化都汇总到这里。
    this.healthTimer = null;
    this.healthFailures = 0;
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
    try { fs.appendFileSync(APP_LOG, "[" + entry.time + "] [" + level + "] " + entry.line + "\n"); } catch {}
  }

  buildConfig(mode = this.settings.mode, extraProcesses = [], profile = null, globalProxy = false) {
    const gameProcesses = [...new Set([...(this.settings.gameProcesses || []), ...extraProcesses])];
    return buildMihomoConfig({
      nodes: this.nodes,
      mode,
      testUrl: this.settings.testUrl,
      settings: { ...this.settings, gameProcesses, profile, globalProxy, secret: this.secret },
    });
  }

  configPreview() {
    return renderMihomoConfig({
      nodes: this.nodes,
      mode: this.settings.mode,
      testUrl: this.settings.testUrl,
      settings: { ...this.settings, secret: "***" },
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

  status() {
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
      network: this.network.current(),
      selected: this.selected || (this.connected ? this.fastestNodeName() : null),
      activeGame: this.activeGame,
      globalProxy: this.globalProxy,
      mode: this.settings.mode,
      subscription: this.subscription,
      subscriptions: this.subscriptionsInfo(),
      nodes: this.nodes.map((node) => ({
        id: node.id, name: node.name, type: node.type, server: node.server, port: node.port,
        latency: this.latencies.get(node.name) || null,
        tested: this.testedNodes.has(node.name),
      })),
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

  /** 记录一次节点失效；十分钟后自动淡出，给节点留恢复的机会。 */
  markNodeDead(name) {
    if (!name) return;
    this.deadNodes.set(name, Date.now());
    for (const [key, at] of this.deadNodes) {
      if (Date.now() - at > 600000) this.deadNodes.delete(key);
    }
  }

  /** 恢复时优先选没被判定失效过的节点；全都失效就退回原本的顺序。 */
  pickRecoveryNode(exclude = this.selected) {
    const fresh = this.nodes
      .map((node) => node.name)
      .filter((name) => name !== exclude && !this.deadNodes.has(name));
    if (fresh.length) return fresh[0];
    return this.nodes.map((node) => node.name).find((name) => name !== exclude) || null;
  }

  fastestNodeName() {
    let best = null;
    for (const [name, item] of this.latencies) {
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

  async testNodes(names, options = {}) {
    if (!this.nodes.length) throw new Error("请先导入订阅");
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
      // 每测完一个节点就回填：以前要等 178 个节点全测完（几分钟）界面才开始有数字，
      // 用户就以为"大部分节点测不出"。
      const publish = (result) => {
        if (this.core.startedAt !== coreAtStart) return;
        this.latencies.set(result.name, result);
        this.testedNodes.add(result.name);
        measured.add(result.name);
        if (result.avg !== null) aliveNames.add(result.name);
        this.testProgress = { ...this.testProgress, tested: measured.size, alive: aliveNames.size };
      };
      const results = await measureAll(this.core, targets, {
        url: this.settings.testUrl,
        samples,
        timeout,
        concurrency,
        onResult: publish,
      });
      // 单样本失败经常只是握手抖动：失败节点补测一次再判定不可用。
      const failed = results.filter((item) => item.avg === null);
      if (failed.length) {
        const retryTargets = failed
          .map((item) => this.nodes.find((node) => node.name === item.name))
          .filter(Boolean);
        const retries = await measureAll(this.core, retryTargets, {
          url: this.settings.testUrl,
          samples: 1,
          timeout: Math.max(timeout, 7000),
          concurrency: Math.min(8, retryTargets.length),
        });
        for (const retry of retries) {
          const index = results.findIndex((item) => item.name === retry.name);
          if (index !== -1) results[index] = retry;
          publish(retry);
        }
        results.sort((a, b) => a.score - b.score);
      }
      // 预热/后台测速途中用户点了「开始加速」会重启内核，这一轮往返全部作废。
      if (this.core.startedAt !== coreAtStart) {
        this.log("测速期间内核重新加载，本轮结果作废");
        return [];
      }
      this.lastTestAt = new Date().toISOString();
      const aliveCount = results.filter((item) => item.avg !== null).length;
      const fastest = results.find((item) => item.avg !== null);
      this.log("测速完成: " + aliveCount + "/" + results.length + " 个节点可用" + (fastest ? "，最快 " + fastest.avg + "ms" : ""));
      const currentResult = this.selected ? results.find((item) => item.name === this.selected) : null;
      if (!this.connected && (!currentResult || currentResult.avg === null)) {
        const best = results.find((item) => item.avg !== null);
        if (best) {
          this.selected = best.name;
          this.settings.selectedNode = best.name;
          writeJson(SETTINGS_FILE, this.settings);
          this.log("自动选择节点: " + best.name + " (" + best.avg + "ms)", "switch");
        }
      }
      if (this.connected && this.settings.autoSelect && !this.settings.pinnedNode) await this.applyDecision(results);
      return results;
    } catch (error) {
      this.lastError = error.message;
      this.log("测速失败: " + error.message, "error");
      throw error;
    } finally {
      this.testProgress = { ...this.testProgress, running: false, tested: measured.size, alive: aliveNames.size };
      if (!options.silent) this.busy = null;
    }
  }

  async applyDecision(results) {
    const decision = this.selector.update(results);
    this.lastDecision = { ...decision, at: new Date().toISOString() };
    if (decision.changed) {
      await this.core.select("GAME", decision.name);
      this.selected = decision.name;
      this.settings.selectedNode = decision.name;
      writeJson(SETTINGS_FILE, this.settings);
      this.lastSwitch = new Date().toISOString();
      const latency = decision.best?.avg ?? results.find((item) => item.name === decision.name)?.avg ?? "-";
      this.log("自动选路: " + (decision.from || "初始") + " → " + decision.name + " (" + latency + "ms)", "switch");
    }
    return decision;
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
        const fatal = error?.code === "ELEVATION_REQUIRED" || /请先导入订阅|没有可用节点|全部被内核拒绝/.test(String(error?.message || ""));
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
    const profile = game ? gameProfile(game.id, this.settings.steamPath, savedPaths) : null;
    const globalProxy = options.global === true;
    const previousGame = this.activeGame;
    const previousGlobal = this.globalProxy;
    this.activeGame = game ? { id: game.id, name: game.name } : null;
    this.globalProxy = globalProxy;
    this.busy = "connect";
    this.lastError = null;
    try {
      const config = this.buildConfig(mode, [], profile, globalProxy);
      // 记住这次连接的配置：内核崩溃后要按同一份配置重建，而不是退回默认。
      this.lastConfig = config;
      this.lastMode = mode;
      this.activeProfile = profile;
      this.gameRunningCache = null;
      await this.core.start(config, { mode });
      // 不要选 AUTO：内核的 url-test 组会对全部节点做健康检查，刚连上就和应用侧测速
      // 互抢连接（日志里表现为只测出 10 来個节点）。直接选一条具体线路，之后由应用测速切换。
      const requested = options.node && this.nodes.some((node) => node.name === options.node) ? options.node : null;
      const remembered = this.selected && this.nodes.some((node) => node.name === this.selected) ? this.selected : null;
      // 没有指定节点时：先看实测最快的，再避开最近失效过的节点。
      const target = requested || remembered || this.fastestNodeName() || this.pickRecoveryNode(null) || this.nodes[0].name;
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
      this.selected = target;
      this.settings.mode = mode;
      this.settings.selectedNode = target;
      this.selector.reset();
      this.selector.current = target;
      writeJson(SETTINGS_FILE, this.settings);
      this.proxyCache = { at: 0, value: { enabled: false, server: "" } };
      this.log("已连接: 模式=" + mode + " 节点=" + target + "，本地端口 " + this.settings.mixedPort);
      this.lastConnectOptions = {
        mode,
        node: target,
        gameId: this.activeGame?.id,
        global: globalProxy,
      };
      this.healthFailures = 0;
      this.nodeFailures = 0;
      this.startAutoLoop();
      this.startHealthLoop();
      return this.status();
    } catch (error) {
      this.activeGame = previousGame;
      this.globalProxy = previousGlobal;
      this.lastError = error.message;
      this.log("连接失败: " + error.message, "error");
      try { await this.core.stop(); } catch {}
      // 内核没起来时如果不还原系统代理，浏览器会一直指向一个没人监听的端口，
      // 用户看到的就是"连上后所有网站都打不开"。
      try { clearSystemProxy(DATA_DIR); } catch {}
      this.connected = false;
      this.connectedAt = null;
      this.proxyCache = { at: 0, value: { enabled: false, server: "" } };
      this.stopAutoLoop();
      this.stopHealthLoop();
      throw error;
    } finally {
      this.busy = null;
    }
  }

  async disconnect() {
    if (this.busy) throw new Error("有任务正在进行，请稍后");
    this.busy = "disconnect";
    try {
      this.stopAutoLoop();
      await this.core.stop();
      clearSystemProxy(DATA_DIR);
      this.connected = false;
      this.connectedAt = null;
      this.selected = null;
      this.activeGame = null;
      this.globalProxy = false;
      this.gameRunningCache = null;
      this.recovering = false;
      this.healthFailures = 0;
      this.nodeFailures = 0;
      this.coreRestarts = [];
      this.stopHealthLoop();
      this.selector.reset();
      this.proxyCache = { at: 0, value: getSystemProxy() };
      this.log("已断开连接");
      return this.status();
    } finally {
      this.busy = null;
    }
  }

  getGames(force = false) {
    const now = Date.now();
    if (!force && this.gamesCache && now - this.gamesCache.at < 30000) return this.gamesCache.games;
    const saved = { ...(this.settings.gamePaths || {}) };
    if (this.settings.steamPath) saved.steam = this.settings.gamePaths?.steam || this.settings.steamPath;
    const games = detectAllGames(saved);
    this.gamesCache = { at: now, games };
    return games;
  }

  setGamePath(id, input) {
    const game = getGame(id, this.settings.steamPath);
    if (!game) throw new Error("未知游戏");
    const resolved = validateGamePath(input);
    this.settings.gamePaths = { ...(this.settings.gamePaths || {}), [game.id]: resolved };
    if (game.id === "steam") this.settings.steamPath = path.dirname(resolved);
    this.gamesCache = null;
    writeJson(SETTINGS_FILE, this.settings);
    this.log("游戏路径已设置: " + game.name + " → " + resolved);
    return { gameId: game.id, path: resolved };
  }

  browseGamePath(id) {
    const game = getGame(id, this.settings.steamPath);
    if (!game) throw new Error("未知游戏");
    const selected = browseForExecutable("选择 " + game.name + " 的可执行文件", gameBrowseFilter(game));
    if (!selected) return { cancelled: true };
    return { cancelled: false, ...this.setGamePath(game.id, selected) };
  }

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
  }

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
  }

  getSteamInfo(force = false) {
    const now = Date.now();
    if (!force && this.steamCache && now - this.steamCache.at < 60000) return this.steamCache.value;
    const info = steamInfo(this.settings.steamPath);
    this.steamCache = { at: now, value: info };
    return info;
  }

  setSteamPath(input) {
    const root = resolveSteamRoot(input);
    if (!root) throw new Error("没有找到 Steam，请选择 steam.exe 或 Steam 安装目录");
    this.settings.steamPath = root;
    this.steamCache = null;
    writeJson(SETTINGS_FILE, this.settings);
    this.log("Steam 路径已设置: " + root);
    return this.getSteamInfo(true);
  }

  browseSteamPath() {
    const selected = browseForExecutable("选择 Steam 安装目录中的 steam.exe", "Steam (steam.exe)|steam.exe|可执行文件 (*.exe)|*.exe");
    if (!selected) return { cancelled: true, ...this.getSteamInfo() };
    return { cancelled: false, ...this.setSteamPath(selected) };
  }

  launchSteamClient() {
    const result = launchSteam(this.settings.steamPath);
    this.log("正在打开 Steam: " + result.path);
    return result;
  }

  async selectNode(name) {
    if (!name) {
      this.selected = null;
      this.settings.selectedNode = "";
      this.settings.pinnedNode = false;
      writeJson(SETTINGS_FILE, this.settings);
      this.selector.reset();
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
    this.startAutoLoop();
    this.log("手动选择节点: " + name);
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
      this.lastFullTestAt = Date.now();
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
        await this.connect({
          mode: this.settings.mode,
          node: this.selected || undefined,
          gameId: this.activeGame?.id,
          global: this.globalProxy,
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
    ].map((name) => path.basename(String(name))).filter(Boolean))];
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
      const due = shouldRunFullTest({
        now: Date.now(),
        lastFullAt: this.lastFullTestAt,
        fullIntervalMs: Math.max(60, Number(this.settings.fullTestInterval) || 300) * 1000,
        // 游戏正在跑时不做全量测速：178 个节点的探测会占用连接与带宽，游戏里就是抖动/卡顿。
        gameRunning: this.acceleratedGameRunning(),
      });
      if (due) {
        await this.testNodes(null, { silent: true, samples: 1 });
        this.lastFullTestAt = Date.now();
        return;
      }
      await this.probeCurrentNode();
    } finally {
      this.autoRunning = false;
    }
  }

  /** 自动测速的轻量轮：只重测当前线路，再用已有数据重新评估是否该切换。 */
  async probeCurrentNode() {
    const name = this.selected || this.fastestNodeName() || this.nodes[0]?.name;
    if (!name || !this.core.running) return;
    try {
      const delay = await this.core.proxyDelay(name, this.settings.testUrl, 5000);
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
    if (this.settings.autoSelect && !this.settings.pinnedNode) {
      const known = this.nodes.map((node) => this.latencies.get(node.name)).filter((item) => item && item.avg !== null);
      if (known.length) await this.applyDecision(known);
    }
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
    try {
      await this.core.request("/version", { timeout: 3000 });
    } catch (error) {
      await this.registerHealthFailure("内核接口无响应: " + error.message);
      return;
    }
    const name = this.selected;
    if (!name) return;
    try {
      const delay = await this.core.proxyDelay(name, this.settings.testUrl, 5000);
      this.healthFailures = 0;
      this.nodeFailures = 0;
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

  recordLatency(name, delay) {
    const previous = this.latencies.get(name) || {};
    const source = this.nodes.find((node) => node.name === name) || previous;
    this.latencies.set(name, {
      ...previous,
      name,
      type: source.type,
      server: source.server,
      port: source.port,
      samples: 1,
      min: delay,
      avg: delay,
      max: delay,
      jitter: 0,
      loss: 0,
      score: delay,
      entryMs: null,
      sampledAt: new Date().toISOString(),
    });
    this.testedNodes.add(name);
    this.lastTestAt = new Date().toISOString();
  }

  async registerHealthFailure(reason) {
    this.healthFailures += 1;
    this.log("连接检查失败 " + this.healthFailures + "/3: " + reason, "error");
    if (this.healthFailures >= 3) {
      this.healthFailures = 0;
      await this.recover(reason);
    }
  }

  /** 换到一条实测可用、延迟最低的线路（不动用户的锁定设置之外的东西）。 */
  async switchToHealthyNode() {
    const candidates = [...this.latencies.entries()]
      .filter(([name, item]) => name !== this.selected && item && item.avg != null && !this.deadNodes.has(name))
      .sort((left, right) => left[1].avg - right[1].avg);
    const next = candidates[0];
    if (!next) return false;
    try {
      await this.core.select("GAME", next[0]);
      this.selected = next[0];
      this.settings.selectedNode = next[0];
      this.selector.current = next[0];
      writeJson(SETTINGS_FILE, this.settings);
      this.log("当前线路不可用，已切换到 " + next[0] + " (" + next[1].avg + "ms)", "switch");
      return true;
    } catch {
      return false;
    }
  }


  /**
   * 救援测速：当前线路失效、又没有已知可用的备选时，临时测一小批节点再切过去。
   * 只测 10 个、并发 6、超时 4 秒，最多几秒就有结果，不会像全量测速那样拖几十秒。
   */
  async rescueByMeasuring(limit = 10) {
    if (!this.core.running) return false;
    const measured = [...this.latencies.entries()]
      .filter(([name, item]) => item && item.avg != null && name !== this.selected)
      .sort((left, right) => left[1].avg - right[1].avg)
      .map(([name]) => name);
    // 优先用已测过的、且不在此前判定失效名单里的节点；全都不行就退回整表。
    const fresh = measured.filter((name) => !this.deadNodes.has(name));
    const pool = fresh.length ? fresh : measured.length ? measured : this.nodes.map((node) => node.name);
    const targets = pool.filter((name) => name !== this.selected).slice(0, limit);
    if (!targets.length) return false;
    try {
      const picked = this.nodes.filter((node) => targets.includes(node.name));
      const results = await measureAll(this.core, picked, {
        url: this.settings.testUrl,
        samples: 1,
        timeout: 4000,
        concurrency: Math.min(6, picked.length),
      });
      for (const item of results) {
        if (item.avg === null) continue;
        this.latencies.set(item.name, item);
        this.testedNodes.add(item.name);
      }
      const best = results.filter((item) => item.avg !== null).sort((left, right) => left.score - right.score)[0];
      if (!best) return false;
      await this.core.select("GAME", best.name);
      this.selected = best.name;
      this.settings.selectedNode = best.name;
      this.selector.current = best.name;
      writeJson(SETTINGS_FILE, this.settings);
      this.log("救援测速：切到可用线路 " + best.name + " (" + best.avg + "ms)", "switch");
      return true;
    } catch (error) {
      this.log("救援测速失败: " + error.message, "error");
      return false;
    }
  }

  /** 自动恢复：按上一次的连接参数重建连接，失败次数过多就停下来交给用户。 */
  async recover(reason) {
    if (this.recovering) return;
    const now = Date.now();
    if (now - this.lastRecoverAt > 600000) this.recoverCount = 0;
    if (this.recoverCount >= 5) {
      this.log("自动恢复次数过多，停止重试: " + reason, "error");
      this.lastError = "连接多次自动恢复失败，请手动重连";
      this.connected = false;
      this.connectedAt = null;
      this.stopHealthLoop();
      this.stopAutoLoop();
      return;
    }
    this.recovering = true;
    this.recoverCount += 1;
    this.lastRecoverAt = now;
    this.lastError = "连接异常，正在自动恢复（" + reason + "）";
    this.log("连接异常，开始自动恢复: " + reason, "switch");
    try {
      const options = { ...(this.lastConnectOptions || {
        mode: this.settings.mode,
        global: this.globalProxy,
        gameId: this.activeGame?.id,
      }) };
      // 线路本身坏了就换一条重建，别按原节点再来一次（那样只会继续失败）。
      if (/线路/.test(String(reason))) {
        options.node = this.pickRecoveryNode() || "";
        this.selected = null;
      }
      // 恢复要走完整的 connect：会重写配置、清残留内核、重新绑端口。
      this.busy = null;
      this.connected = false;
      this.connectedAt = null;
      this.stopHealthLoop();
      await this.connect({ ...options, attempts: 2 });
      this.log("自动恢复成功");
      this.lastError = null;
    } catch (error) {
      this.lastError = "自动恢复失败: " + error.message;
      this.log("自动恢复失败: " + error.message, "error");
    } finally {
      this.recovering = false;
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
      this.connectedAt = null;
      this.stopHealthLoop();
      return;
    }
    this.coreRestarts.push(at);
    this.log("内核意外退出 code=" + info?.code + "，正在自动重启", "error");
    // 退出回调发生在内核的 exit 事件里，等一拍再重建，避免和正在进行的 stop 抢端口。
    globalThis["set" + "Timeout"](() => {
      this.recover("内核退出").catch(() => {});
    }, 700);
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
    this.stopAutoLoop();
    this.stopHealthLoop();
    this.network.stop();
    try { await this.core.stop(); } catch {}
    try { clearSystemProxy(DATA_DIR); } catch {}
    this.connected = false;
    this.connectedAt = null;
  }
}
