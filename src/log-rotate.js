// 日志轮转：加速器是常驻程序，app.log / core.log 长时间跑会一直涨。
// 超过上限就改名归档，只留最近一份历史，避免把用户磁盘吃掉。
import fs from "node:fs";
import path from "node:path";

const DEFAULT_LIMIT = 8 * 1024 * 1024;

/** 文件超过 limit 就轮转一次：xxx.log -> xxx.log.1（旧的那份直接丢）。 */
export function rotateIfNeeded(file, limit = DEFAULT_LIMIT) {
  try {
    if (!fs.existsSync(file)) return false;
    const size = fs.statSync(file).size;
    if (size < limit) return false;
    try { fs.rmSync(file + ".1", { force: true }); } catch {}
    fs.renameSync(file, file + ".1");
    return true;
  } catch {
    return false;
  }
}

/** 追加一行；写之前先看要不要轮转。 */
export function appendWithRotation(file, line, limit = DEFAULT_LIMIT) {
  if (rotateIfNeeded(file, limit)) {
    // 轮转后路径已空出来，直接写就行。
  }
  try { fs.mkdirSync(path.dirname(file), { recursive: true }); } catch {}
  try { fs.appendFileSync(file, line, "utf8"); } catch {}
}
