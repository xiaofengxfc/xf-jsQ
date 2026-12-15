// 下载 GeoSite 数据库（geosite.dat），随安装包内置。
//
// 两个落点：
//   core/geosite.dat                         → Windows 安装包（程序启动时复制进数据目录）
//   android/app/src/main/assets/geosite.dat  → Android APK（assets 里那份，Kotlin 侧复制）
//
// 用法：
//   node scripts/fetch-geosite.mjs                      # 默认 core/geosite.dat
//   node scripts/fetch-geosite.mjs --android
//   node scripts/fetch-geosite.mjs <目标路径> --force
//
// 这份库 4MB 上下，隔段时间就更新，不入库：打包流水线每次重新取。
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const MIN_BYTES = 1_000_000;
const MARKER = "google.com";
const TIMEOUT_MS = 120_000;
const URLS = [
  "https://fastly.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@release/geosite.dat",
  "https://gh-proxy.com/https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/geosite.dat",
  "https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/geosite.dat",
  "https://cdn.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@release/geosite.dat",
];

export function looksValid(file) {
  try {
    const stat = fs.statSync(file);
    if (!stat.isFile() || stat.size < MIN_BYTES) return false;
    const fd = fs.openSync(file, "r");
    try {
      const head = Buffer.alloc(256 * 1024);
      const read = fs.readSync(fd, head, 0, head.length, 0);
      return head.subarray(0, read).includes(Buffer.from(MARKER, "latin1"));
    } finally {
      fs.closeSync(fd);
    }
  } catch {
    return false;
  }
}

export async function ensureGeosite(target, force = false, log = console.log) {
  if (!force && looksValid(target)) {
    log("GeoSite 库已存在且可用: " + target);
    return target;
  }
  fs.mkdirSync(path.dirname(target), { recursive: true });

  let lastError = null;
  for (const url of URLS) {
    try {
      log("下载 GeoSite 库: " + url);
      const response = await fetch(url, { signal: AbortSignal.timeout(TIMEOUT_MS) });
      if (!response.ok) throw new Error("HTTP " + response.status);
      const buffer = Buffer.from(await response.arrayBuffer());
      if (buffer.length < MIN_BYTES || !buffer.includes(Buffer.from(MARKER, "latin1"))) {
        throw new Error("下载内容不是有效的 GeoSite 数据库");
      }
      const part = target + ".part";
      fs.writeFileSync(part, buffer);
      try {
        fs.renameSync(part, target);
      } catch {
        fs.rmSync(target, { force: true });
        fs.renameSync(part, target);
      }
      log("GeoSite 库就绪: " + target + "（" + buffer.length + " 字节）");
      return target;
    } catch (error) {
      lastError = error;
      log("镜像不可用: " + url + "（" + (error.message || error) + "）");
    }
  }
  throw new Error("GeoSite 库准备失败: " + (lastError?.message || lastError));
}

async function main() {
  const args = process.argv.slice(2);
  const force = args.includes("--force");
  const android = args.includes("--android");
  const explicit = args.find((item) => !item.startsWith("--"));
  const target = path.resolve(
    explicit
      ? explicit
      : android
        ? path.join(ROOT, "android", "app", "src", "main", "assets", "geosite.dat")
        : path.join(ROOT, "core", "geosite.dat")
  );
  try {
    await ensureGeosite(target, force);
  } catch (error) {
    console.error(error.message || error);
    process.exit(1);
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  await main();
}
