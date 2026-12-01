// 已安装游戏的图标兜底：清单里没有封面（不少国内网游/独立客户端）时，
// 直接读 exe 自带的图标，总比首字母色块更像"游戏"。
import path from "node:path";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const SCRIPT = path.join(path.dirname(fileURLToPath(import.meta.url)), "..", "scripts", "catalog", "extract-icon.ps1");
const cache = new Map();

/** exe 路径 → data:image/png;base64,...（读不到返回空字符串）。结果按路径缓存在内存里。 */
export function exeIconDataUri(filePath) {
  const key = String(filePath || "").trim();
  if (!key) return "";
  if (cache.has(key)) return cache.get(key);
  let uri = "";
  try {
    const result = spawnSync("powershell.exe", [
      "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File", SCRIPT, "-Path", key,
    ], { encoding: "utf8", windowsHide: true, timeout: 10000 });
    const base64 = String(result.stdout || "").trim();
    if (base64.length > 100 && /^[A-Za-z0-9+/=]+$/.test(base64)) uri = "data:image/png;base64," + base64;
  } catch {}
  cache.set(key, uri);
  return uri;
}
