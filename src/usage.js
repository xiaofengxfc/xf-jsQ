// 累计加速时长：连接时开始计时，断开时把这一段累加进总量并落盘。
// 只记账真实连通的时段（恢复/重连会先断开再连，不会重复计入）。
import fs from "node:fs";
import path from "node:path";
import { writeJson } from "./app-store.js";

const FILE_NAME = "usage.json";
// 单段超过 24 小时按 24 小时封顶：电脑睡眠/时钟跳变时别把一年都记进去。
const MAX_SEGMENT_MS = 24 * 60 * 60 * 1000;

function emptyStats() {
  return { totalMs: 0, sessions: 0, lastAt: null, since: null };
}

/** 读出历史统计；文件不存在或损坏都当成全新开始。 */
export function readUsage(dataDir) {
  try {
    const parsed = JSON.parse(fs.readFileSync(path.join(dataDir, FILE_NAME), "utf8"));
    return {
      totalMs: Math.max(0, Number(parsed.totalMs) || 0),
      sessions: Math.max(0, Number(parsed.sessions) || 0),
      lastAt: parsed.lastAt || null,
      // 进程崩过时这里会是上次留下的开始时刻，可以用它把漏掉的一段补回来。
      since: parsed.since || null,
    };
  } catch {
    return emptyStats();
  }
}

export function writeUsage(dataDir, stats) {
  writeJson(path.join(dataDir, FILE_NAME), stats);
}

/**
 * 把「当前这一段」结算进总量。
 * 返回新的统计对象；没有有效时段时原样返回，不写盘。
 */
export function settleSegment(dataDir, startedAt, now = Date.now()) {
  const stats = readUsage(dataDir);
  const start = Number(startedAt) || 0;
  if (!start || now <= start) {
    // 没有开始时刻（或时钟回拨）：只清掉残留的 since，不动总量。
    if (stats.since) { writeUsage(dataDir, { ...stats, since: null }); }
    return stats;
  }
  const elapsed = Math.min(now - start, MAX_SEGMENT_MS);
  const next = {
    totalMs: stats.totalMs + elapsed,
    sessions: stats.sessions + 1,
    lastAt: new Date(now).toISOString(),
    since: null,
  };
  writeUsage(dataDir, next);
  return next;
}

/** 连接成功时记下起始时刻（同时落盘，进程被杀也能在下次启动补账）。 */
export function markSessionStart(dataDir, startedAt = Date.now()) {
  const stats = readUsage(dataDir);
  writeUsage(dataDir, { ...stats, since: new Date(startedAt).toISOString() });
  return startedAt;
}

/**
 * 进程启动时补账：上次如果没正常断开就退出了，把 since 到「上次活动可见」的那段补上。
 * 只在 since 存在时处理，且封顶 24 小时。
 */
export function recoverDanglingSegment(dataDir, now = Date.now()) {
  const stats = readUsage(dataDir);
  if (!stats.since) return stats;
  const startedAt = Date.parse(stats.since);
  if (!Number.isFinite(startedAt) || now <= startedAt) {
    writeUsage(dataDir, { ...stats, since: null });
    return { ...stats, since: null };
  }
  const elapsed = Math.min(now - startedAt, MAX_SEGMENT_MS);
  const next = {
    totalMs: stats.totalMs + elapsed,
    sessions: stats.sessions + 1,
    lastAt: new Date(now).toISOString(),
    since: null,
  };
  writeUsage(dataDir, next);
  return next;
}
