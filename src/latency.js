import net from "node:net";

export function tcpPing(host, port, timeout = 3000) {
  return new Promise((resolve, reject) => {
    const started = performance.now();
    const socket = net.connect({ host, port });
    let settled = false;
    const finish = (error) => {
      if (settled) return;
      settled = true;
      socket.destroy();
      if (error) reject(error);
      else resolve(Math.round(performance.now() - started));
    };
    socket.setTimeout(timeout);
    socket.once("connect", () => finish(null));
    socket.once("timeout", () => finish(new Error("TCP 连接超时")));
    socket.once("error", (error) => finish(error));
  });
}

/** 综合分：延迟 + 抖动 + 丢包。测速统计与单次探测都走这里，免得两处各算一套。 */
export function scoreOf(avg, jitter = 0, loss = 0) {
  return Math.round(Number(avg) + Number(jitter || 0) * 1.5 + Number(loss || 0) * 800);
}

/** 游戏里一轮小批测速的规模：够刷新"当前线路 + 几条最优候选"，又不占游戏带宽。 */
export const GAME_BATCH_SIZE = 8;

/**
 * 走 GAME 分组的流量达到这个速率，就按"对局中"处理。
 *
 * 门槛刻意压得极低，只用来区分"在对局里交换数据"和"完全没有交换"：
 * 在线对局是"小包高频"，位置同步加语音也就几 KB/s；而高延迟线路上单条 TCP
 * 在 700ms 采样窗口里也就能挪几百字节（实测 3.6 秒 RTT 满速下载只到 1～3KB/s）。
 * 大厅/加载页要么完全没包（idle），要么是 CDN 大包的突发（会判成 active，宁可保守）。
 */
export const GAME_ACTIVE_BYTES_PER_SEC = 512;

/**
 * 此刻能不能安全换线。
 *
 * 实测（mihomo 1.19.34，长连接中途 `PUT /proxies/GAME`）：换组不会拆掉已经建立的连接，
 * 旧连接继续走老线路，只有新连接走新线路。所以游戏里的风险不是"换线拆了正在跑的对局"，
 * 而是"游戏新开的会话换了出口 IP，服务端认不出这是同一个人"。
 * 判定因此看 GAME 分组上此刻有没有对局流量，而不是"游戏进程在不在"。
 *
 * 返回 "idle" | "light" | "active"。
 */
export function gameWindowOf(traffic) {
  // 读不到流量（内核接口失败）按最保守的算：宁可这轮不换，也不赌一次掉线。
  if (!traffic) return "active";
  if (!traffic.connections) return "idle";
  return traffic.bytesPerSec >= GAME_ACTIVE_BYTES_PER_SEC ? "active" : "light";
}

/**
 * 从选路上下文里取游戏流量窗口。
 *
 * `gameRunning` 只有"在跑/没跑"两态（旧调用点），对不上"对局流量正在跑"这个真正的判据；
 * 给了 `gameWindow` 就用它，否则按进程状态退化成"有游戏就是对局中"——宁可少换，不能多断。
 */
export function switchWindow(context = {}) {
  const window = context.gameWindow;
  if (window === "idle" || window === "light" || window === "active") return window;
  return context.gameRunning === true ? "active" : "idle";
}

/** 游戏里当前线路是不是已经烂到"不换也是掉线"：只有这时才值得在对局中换线。 */
export function gameLineUnusable(currentAvg, bestAvg) {
  return Number(currentAvg) > 300 && Number(currentAvg) >= Number(bestAvg) * 3;
}

function stats(values, failures, samples) {
  if (!values.length) {
    return { min: null, avg: null, max: null, jitter: null, loss: 1, score: Number.POSITIVE_INFINITY };
  }
  const min = Math.min(...values);
  const max = Math.max(...values);
  const avg = Math.round(values.reduce((sum, value) => sum + value, 0) / values.length);
  let jitter = 0;
  if (values.length > 1) {
    let total = 0;
    for (let index = 1; index < values.length; index += 1) total += Math.abs(values[index] - values[index - 1]);
    jitter = Math.round(total / (values.length - 1));
  }
  const ratio = failures / Math.max(1, samples);
  return {
    min,
    avg,
    max,
    jitter,
    loss: Number(ratio.toFixed(2)),
    score: scoreOf(avg, jitter, ratio),
  };
}

/**
 * 主目标之外的备选测速目标。
 * 同一个节点对不同域名的可达性差别很大（机场有的出口只放行部分域名、有的域名在该地区被干扰），
 * 以前只认 gstatic 一个目标，测不通就直接判「不可用」，实际上换个目标就能通。
 */
export const BACKUP_TEST_URLS = [
  "https://cp.cloudflare.com/generate_204",
  "http://www.gstatic.com/generate_204",
];

/** 一轮测速里一个节点都没通：多半是测速目标/内核/网络的问题，不是这些节点全坏了。 */
export function allProbesFailed(results) {
  const list = Array.isArray(results) ? results : [];
  return list.length > 1 && list.every((item) => !item || item.avg == null);
}

/**
 * 把一次探测结果并进这个节点的历史记录。
 * 一次失败不足以判死：已经有可用结果时先保留（记一次连续失败），连续确认失败才翻成不可用。
 * 界面靠 avg 是否为空区分「不可用」，所以未确认的失败必须留住上一次的 avg。
 */
export function mergeProbeResult(previous, result, options = {}) {
  const confirmFailures = Math.max(1, Number(options.confirmFailures) || 2);
  const prior = previous && typeof previous === "object" ? previous : null;
  if (result && result.avg != null) return { ...result, failStreak: 0, lastError: null };
  const failStreak = Number(prior?.failStreak || 0) + 1;
  const confirmed = failStreak >= confirmFailures;
  // 只有「上一轮还能用、这次没测通」才先留着：本来就测不通的节点该照实标不可用。
  const keepPrevious = !confirmed && prior && prior.avg != null;
  // 保留上一轮的 avg 只用于界面展示；score 必须作废，否则这条"这次根本没测通"的节点
  // 会带着旧分数继续参与排序，被自动选路当成最快线路切过去。
  const base = keepPrevious
    ? { ...prior, score: Number.POSITIVE_INFINITY }
    : { ...(result || {}) };
  return {
    ...base,
    failStreak,
    lastError: String((result?.errors || [])[0] || result?.error || "探测失败"),
  };
}

/**
 * 把一次成功探测并进已有测速统计（心跳、影子采样都走这里）。
 *
 * 以前是整条覆盖：一次探测就把上一轮的 jitter、丢包惩罚抹成单点值，
 * 于是"刚被探过"的节点在按 score 排序时总显得比真实水平更好，换线判断跟着抖。
 * 用指数加权：新样本占 alpha，历史占 1-alpha，既跟得上变化又不会被单次抖动带跑。
 * 但偏离历史 3 倍以上时不加权——那不是抖动，是线路换了状态，旧统计已经不代表现在。
 */
export function mergeLatency(previous, value, options = {}) {
  const alpha = Math.min(0.9, Math.max(0.05, Number(options.alpha) || 0.4));
  const prior = previous && previous.avg != null ? previous : null;
  const delay = Math.max(1, Math.round(Number(value) || 0));
  const identity = {};
  for (const key of ["name", "type", "server", "port"]) {
    if (options[key] != null) identity[key] = options[key];
  }
  const sampledAt = new Date().toISOString();
  const fresh = {
    samples: 1,
    min: delay,
    avg: delay,
    max: delay,
    jitter: 0,
    loss: 0,
    score: delay,
    last: delay,
    entryMs: null,
    failStreak: 0,
    lastError: null,
    sampledAt,
  };
  if (!prior) return { ...identity, ...fresh };
  const priorAvg = Number(prior.avg);
  // 一下子快了/慢了三倍：按单次样本重开，否则"线路突然变好"要好几轮才排得上去。
  const ratio = delay / priorAvg;
  if (ratio >= 3 || ratio <= 1 / 3) return { ...prior, ...identity, ...fresh };
  const avg = Math.round(priorAvg * (1 - alpha) + delay * alpha);
  // 抖动取与上一个样本的差（RTP 口径），而不是与均值比：均值本身在跟着样本走，
  // 用它算会把"线路整体变了一次"记成一长串抖动。
  const deviation = Math.abs(delay - Number(prior.last ?? priorAvg));
  const jitter = Math.round((Number(prior.jitter) || 0) * (1 - alpha) + deviation * alpha);
  // 成功一次不代表一直稳：历史丢包按同一系数衰减，而不是直接清零。
  const loss = Math.round((Number(prior.loss) || 0) * (1 - alpha) * 100) / 100;
  // min/max 是"最近的波动区间"：跟着样本滑动，不取历史极值（否则时间一长就永远是 0 和峰值）。
  const low = Math.round((Number(prior.min) || priorAvg) * (1 - alpha) + Math.min(delay, priorAvg) * alpha);
  const high = Math.round((Number(prior.max) || priorAvg) * (1 - alpha) + Math.max(delay, priorAvg) * alpha);
  return {
    ...prior,
    ...identity,
    samples: Math.min(50, (Number(prior.samples) || 1) + 1),
    min: low,
    avg,
    max: high,
    jitter,
    loss,
    score: scoreOf(avg, jitter, loss),
    last: delay,
    entryMs: null,
    failStreak: 0,
    lastError: null,
    sampledAt,
  };
}

/**
 * 后台一轮测速测哪些节点。
 *
 * 以前每轮把全部节点扫一遍（178 个），绝大多数探测只是把"已经知道很慢"的节点再确认一次。
 * 现在按价值排序取一批：当前线路 → 没测过的 → 历史最优的一批 → 游标轮转的其余节点。
 * 未被选中的节点下一轮会轮到，全表仍然能被覆盖，但每轮开销只剩一小部分。
 */
export function planTestBatch(options = {}) {
  const nodes = Array.isArray(options.nodes) ? options.nodes.filter(Boolean) : [];
  const latencies = options.latencies || null;
  const testedNodes = options.testedNodes || null;
  const limit = Math.max(1, Number(options.limit) || 40);
  const current = options.current || null;
  const score = (name) => {
    const item = latencies && typeof latencies.get === "function" ? latencies.get(name) : null;
    if (!item || item.avg == null) return null;
    const value = Number(item.score ?? item.avg);
    return Number.isFinite(value) ? value : Number(item.avg);
  };
  const isTested = (name) => Boolean(testedNodes && typeof testedNodes.has === "function" && testedNodes.has(name));
  if (limit >= nodes.length) return { names: [...nodes], cursor: 0, full: true };

  const names = [];
  const seen = new Set();
  const push = (name) => {
    if (!name || seen.has(name) || names.length >= limit) return;
    seen.add(name);
    names.push(name);
  };

  // 1. 当前线路每轮都测：换不换线首先看它此刻怎么样。
  if (current && nodes.includes(current)) push(current);
  // 2. 从没测过的节点优先：不知道好不好，比刷新一条已知很慢的旧数据更值。
  for (const name of nodes) {
    if (!isTested(name)) push(name);
  }
  // 3. 历史最优的一批：自动选路真正会比较的候选。
  const best = nodes
    .filter((name) => score(name) != null)
    .sort((left, right) => score(left) - score(right));
  const bestQuota = Math.max(2, Math.ceil(limit / 2));
  let pickedBest = 0;
  for (const name of best) {
    if (pickedBest >= bestQuota) break;
    if (seen.has(name)) continue;
    push(name);
    pickedBest += 1;
  }
  // 4. 其余的按游标轮转：测不通的、很久没测的节点都靠这里被重新发现。
  const rest = nodes.filter((name) => !seen.has(name));
  let cursor = Math.max(0, Number(options.cursor) || 0);
  if (rest.length) {
    const take = Math.max(0, limit - names.length);
    const start = cursor % rest.length;
    for (let index = 0; index < take && index < rest.length; index += 1) {
      push(rest[(start + index) % rest.length]);
    }
    cursor = (start + take) % rest.length;
  }
  return { names, cursor, full: false };
}

/**
 * 自动测速的调度：游戏正在跑时不做全量扫描（只探当前线路）；
 * 否则按 fullTestInterval 定期全量扫一次，中间只做轻量探测。
 * 抽成纯函数是为了能用单测锁住"不再每 60 秒全量测 178 个节点"。
 */
export function shouldRunFullTest({ now, lastFullAt, fullIntervalMs, gameRunning, notBefore = 0 }) {
  if (gameRunning) return false;
  // 刚连上（或刚从异常里恢复）时先别扫：178 个节点的探测会和用户刚打开的页面/游戏抢带宽。
  if (Number(now) < Number(notBefore || 0)) return false;
  const interval = Math.max(60000, Number(fullIntervalMs) || 300000);
  return Number(now) - Number(lastFullAt || 0) >= interval;
}

/**
 * 这一拍该做什么：跳过 / 全量一批 / 游戏内小批 / 只探当前线路。
 *
 * 游戏正在跑时不做全量（178 个节点的探测会把带宽和连接数占满），但也不能一直不测：
 * 那样自动选路手里全是几十分钟前的数据，"游戏期间也能自动选择"等于没做。
 * 折中是每到一个间隔只测一小批候选——探测走的是别的节点，不碰游戏正在用的那条连接。
 */
export function planAutoRound({ now, lastFullAt, fullIntervalMs, gameRunning, notBefore = 0, networkBusy = false }) {
  if (networkBusy) return "skip";
  const interval = Math.max(60000, Number(fullIntervalMs) || 300000);
  if (gameRunning) {
    if (Number(now) < Number(notBefore || 0)) return "probe";
    return Number(now) - Number(lastFullAt || 0) >= interval ? "game-batch" : "probe";
  }
  return shouldRunFullTest({ now, lastFullAt, fullIntervalMs, gameRunning, notBefore }) ? "full" : "probe";
}

export async function measureNode(core, node, options = {}) {
  const samples = Math.max(1, Number(options.samples) || 3);
  const url = options.url || "https://www.gstatic.com/generate_204";
  const timeout = Number(options.timeout) || 5000;
  // 主目标之外的备选目标在同一轮里补测：以前是整轮测完再重排一轮，
  // 一百多个节点里坏掉的那批会把总耗时翻倍，现在它们占着各自的并发位就够了。
  const fallbackUrls = (Array.isArray(options.fallbackUrls) ? options.fallbackUrls : [])
    .filter((item) => item && item !== url);
  const values = [];
  const errors = [];
  const noteError = (error) => {
    if (errors.length < 3) errors.push(String(error?.message || error || "超时"));
  };
  let attempts = 0;
  let failures = 0;
  for (let index = 0; index < samples; index += 1) {
    attempts += 1;
    try {
      values.push(await core.proxyDelay(node.name, url, timeout));
    } catch (error) {
      failures += 1;
      noteError(error);
      // 第一个样本就超时，后面的样本基本也一样：继续等只会把并发位占满好几秒。
      // "这次没通"由上层判定（连续两轮失败才标不可用），这里不重复确认。
      if (options.failFast !== false) break;
    }
  }
  let measured = attempts;
  if (!values.length) {
    for (const fallback of fallbackUrls) {
      try {
        values.push(await core.proxyDelay(node.name, fallback, Math.max(timeout, 7000)));
        failures = 0;
        measured = 1;
        errors.length = 0;
        break;
      } catch (error) {
        noteError(error);
      }
    }
  }
  const result = stats(values, failures, measured);
  // entryMs 只用于界面展示"接入机房握手有多快"，绝不参与打分：
  // 同机场的多个节点常常共用同一个 CDN 入口 IP，TCP 握手对所有节点几乎一样，
  // 加了它反而会把真正走不通的线路排到前面。
  return { name: node.name, type: node.type, server: node.server, port: node.port, samples: measured, entryMs: null, ...result, errors };
}

export async function measureAll(core, nodes, options = {}) {
  const concurrency = Math.max(1, Number(options.concurrency) || 12);
  const queue = [...nodes];
  const results = [];
  const total = nodes.length;
  const onResult = typeof options.onResult === "function" ? options.onResult : null;
  let completed = 0;
  const worker = async () => {
    while (queue.length) {
      const node = queue.shift();
      if (!node) return;
      let result;
      try {
        result = await measureNode(core, node, options);
      } catch (error) {
        result = { name: node.name, type: node.type, server: node.server, port: node.port, samples: options.samples || 1, min: null, avg: null, max: null, jitter: null, loss: 1, score: Number.POSITIVE_INFINITY, entryMs: null, errors: [String(error?.message || error)], error: error.message };
      }
      results.push(result);
      completed += 1;
      // 逐条回填：界面不用等整轮测完才看到延迟。
      try { onResult?.(result, completed, total); } catch {}
    }
  };
  await Promise.all(Array.from({ length: Math.min(concurrency, nodes.length) }, worker));
  results.sort((a, b) => a.score - b.score);
  return results;
}

export class AutoSelector {
  // update() 只读取 avg/jitter/loss/score；score 完全由真实代理往返推导。
  constructor(options = {}) {
    this.margin = Number(options.margin) || 20;
    // 相对领先门槛：只有绝对毫秒时，两条高延迟线路差 30ms 也会被当成"值得换"，
    // 可那只是 7% 的改善，换来的却是正在跑的对局被拆一次。
    const ratio = Number(options.ratio);
    this.ratio = Number.isFinite(ratio) && ratio >= 0 ? Math.min(0.9, ratio) : 0.2;
    this.confirm = Math.max(1, Number(options.confirm) || 2);
    // 换一次线等于把正在跑的会话全部重来（游戏里就是掉线），所以自动换线要冷却与回头门槛。
    this.cooldownMs = Number(options.cooldownMs) || 90000;
    this.backoffMs = Number(options.backoffMs) || 600000;
    this.backoffFactor = Number(options.backoffFactor) || 1.5;
    this.current = null;
    this.candidate = null;
    this.lastSwitchAt = 0;
    // 刚被换走的线路（名字 → 时刻）：十分钟内回头要更大的领先幅度。
    this.left = new Map();
  }

  reset() {
    this.current = null;
    this.candidate = null;
    this.lastSwitchAt = 0;
    this.left.clear();
  }

  /** 用户手动选了线路（或建连时确定了线路）：不算自动换线，不进入冷却。 */
  noteSelected(name, now = Date.now()) {
    this.candidate = null;
    if (name) this.left.delete(name);
    this.pruneLeft(now);
  }

  /** 自动换线成功：开始冷却，并记住换走的线路。 */
  recordSwitch(from, now = Date.now()) {
    this.lastSwitchAt = now;
    this.candidate = null;
    if (from) this.left.set(from, now);
    this.pruneLeft(now);
  }

  /**
   * 换线门槛：绝对领先和相对领先都要够。
   * 只看绝对毫秒时，60→85ms（差 25ms）就会换线——这点差别在游戏里根本感觉不到；
   * 而 400→430ms（同样差 30ms）其实只改善 7%，换一次线却要拆掉正在跑的会话。
   * 刚换走的线路回头两个门槛一起提高，避免来回横跳。
   */
  thresholdsFor(name, now) {
    const factor = this.recentlyLeft(name, now) ? this.backoffFactor : 1;
    return {
      gain: this.margin * factor,
      ratio: Math.min(0.8, this.ratio * factor),
    };
  }

  /** 候选要赢多少才算值得换。 */
  worthSwitching(currentResult, best, now) {
    const lead = currentResult.score - best.score;
    const base = Math.abs(currentResult.score);
    const relative = base > 0 ? lead / base : 0;
    const need = this.thresholdsFor(best.name, now);
    return lead >= need.gain && relative >= need.ratio;
  }

  recentlyLeft(name, now) {
    const at = this.left.get(name);
    return at != null && now - at <= this.backoffMs;
  }

  pruneLeft(now) {
    for (const [name, at] of this.left) {
      if (now - at > this.backoffMs) this.left.delete(name);
    }
  }

  /**
   * 一轮测速/探测后的选路。
   *
   * `context.gameWindow`（或旧调用点的 `context.gameRunning`）：此刻的游戏流量窗口。
   * 对局流量正在跑时只有当前线路已经烂到不能玩才换——换线本身不拆已建立的连接，
   * 但游戏新开的会话会换出口 IP，玩家那边就是一次掉线。等流量落到大厅/加载那种
   * 心跳级（light）或者对局结束（idle）再换，这才是"游戏期间也能自动选择"。
   */
  update(results, context = {}) {
    const now = Number(context.now) || Date.now();
    const window = switchWindow(context);
    const usable = results
      .filter((item) => Number.isFinite(item.score) && item.avg !== null)
      .sort((a, b) => a.score - b.score);
    if (!usable.length) return { changed: false, reason: "no-data" };
    const best = usable[0];
    if (!this.current) {
      this.current = best.name;
      this.candidate = null;
      return { changed: true, name: best.name, from: null, reason: "initial", best };
    }
    if (best.name === this.current) {
      this.candidate = null;
      return { changed: false, current: this.current, best };
    }
    const currentResult = usable.find((item) => item.name === this.current);
    if (!currentResult) {
      // 当前线路没有可用数据（探测失败/没测过）：这是"救"，不受冷却和确认限制。
      // 但也要记下"从哪条线换走的"，否则救援换线后回头门槛对这条线路不生效。
      this.candidate = null;
      return this.pick(best, this.current, "rescue", { now });
    }
    const gain = currentResult.score - best.score;
    if (!this.worthSwitching(currentResult, best, now)) {
      this.candidate = null;
      return { changed: false, current: this.current, best, hold: "not-worth" };
    }
    if (this.candidate?.name === best.name) this.candidate.count += 1;
    else this.candidate = { name: best.name, count: 1 };
    if (this.candidate.count < this.confirm) {
      return { changed: false, pending: { ...this.candidate }, best, hold: "unconfirmed" };
    }
    if (window === "active" && !gameLineUnusable(currentResult.avg, best.avg)) {
      return { changed: false, current: this.current, best, hold: "game-running", gameWindow: window };
    }
    if (this.lastSwitchAt > 0 && now - this.lastSwitchAt < this.cooldownMs) {
      return { changed: false, current: this.current, best, hold: "cooling" };
    }
    return this.pick(best, this.current, "better", { now, gain });
  }

  pick(best, from, reason, { now = Date.now(), gain } = {}) {
    this.current = best.name;
    this.candidate = null;
    // 建连时的第一次选线不算"换线"：这时候还没有正在跑的会话可拆，
    // 也不该让刚连上就进入冷却（否则首选线路明显不对时要白等一分半）。
    if (reason !== "initial") {
      this.lastSwitchAt = now;
      if (from) this.left.set(from, now);
      this.pruneLeft(now);
    }
    const decision = { changed: true, name: best.name, from, reason, best };
    if (gain != null) decision.gain = gain;
    return decision;
  }

  /**
   * 切换指令没发出去（内核重启、接口报错）：把状态退回实际在用的线路。
   * 不退回的话选择器会认为已经在新线路上，之后 best === current 再也不会重试。
   */
  revert(from, attempted) {
    this.current = from || null;
    this.candidate = null;
    this.lastSwitchAt = 0;
    if (from) this.left.delete(from);
    if (attempted) this.left.delete(attempted);
  }
}
