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
    this.current = null;
    this.candidate = null;
  }

  reset() {
    this.current = null;
    this.candidate = null;
  }

  update(results) {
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
    const gain = currentResult ? currentResult.score - best.score : Number.POSITIVE_INFINITY;
    if (gain >= this.margin) {
      if (this.candidate?.name === best.name) this.candidate.count += 1;
      else this.candidate = { name: best.name, count: 1 };
      if (this.candidate.count >= this.confirm) {
        const from = this.current;
        this.current = best.name;
        this.candidate = null;
        return { changed: true, name: best.name, from, reason: "better", gain, best };
      }
      return { changed: false, pending: { ...this.candidate }, best };
    }
    this.candidate = null;
    return { changed: false, current: this.current, best };
  }
}
