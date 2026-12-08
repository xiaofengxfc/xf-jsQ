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
  return {
    min,
    avg,
    max,
    jitter,
    loss: Number((failures / samples).toFixed(2)),
    score: Math.round(avg + jitter * 1.5 + (failures / samples) * 800),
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
  const base = keepPrevious ? { ...prior } : { ...(result || {}) };
  return {
    ...base,
    failStreak,
    lastError: String((result?.errors || [])[0] || result?.error || "探测失败"),
  };
}

export async function measureNode(core, node, options = {}) {
  const samples = Math.max(1, Number(options.samples) || 3);
  const url = options.url || "https://www.gstatic.com/generate_204";
  const timeout = Number(options.timeout) || 5000;
  const values = [];
  const errors = [];
  let failures = 0;
  for (let index = 0; index < samples; index += 1) {
    try {
      values.push(await core.proxyDelay(node.name, url, timeout));
    } catch (error) {
      failures += 1;
      if (errors.length < 3) errors.push(String(error?.message || error || "超时"));
    }
  }
  const result = stats(values, failures, samples);
  // entryMs 只用于界面展示"接入机房握手有多快"，绝不参与打分：
  // 同机场的多个节点常常共用同一个 CDN 入口 IP，TCP 握手对所有节点几乎一样，
  // 加了它反而会把真正走不通的线路排到前面。
  return { name: node.name, type: node.type, server: node.server, port: node.port, samples, entryMs: null, ...result, errors };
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

  /** 领先门槛：刚换走的线路回头要 1.5 倍。 */
  thresholdFor(name, now) {
    return this.recentlyLeft(name, now) ? this.margin * this.backoffFactor : this.margin;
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
   * `context.gameRunning`：加速的游戏正在跑。这时只有当前线路已烂到不能玩
   * （>300ms 且比候选慢 3 倍）才允许为速度换线，否则保持——换线就是让玩家掉线。
   */
  update(results, context = {}) {
    const now = Number(context.now) || Date.now();
    const gameRunning = context.gameRunning === true;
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
      this.candidate = null;
      return this.pick(best, null, "rescue", { now });
    }
    const gain = currentResult.score - best.score;
    if (gain < this.thresholdFor(best.name, now)) {
      this.candidate = null;
      return { changed: false, current: this.current, best, hold: "not-worth" };
    }
    if (this.candidate?.name === best.name) this.candidate.count += 1;
    else this.candidate = { name: best.name, count: 1 };
    if (this.candidate.count < this.confirm) {
      return { changed: false, pending: { ...this.candidate }, best, hold: "unconfirmed" };
    }
    if (gameRunning && !(currentResult.avg > 300 && currentResult.avg >= best.avg * 3)) {
      return { changed: false, current: this.current, best, hold: "game-running" };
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
}
