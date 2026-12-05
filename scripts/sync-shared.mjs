import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { SERVER_REGION_DATA } from "../shared/server-regions.js";

export const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
export const SHARED_DIR = path.join(ROOT, "shared");
export const ANDROID_SHARED_DIR = path.join(ROOT, "android", "app", "src", "main", "assets", "www", "shared");
export const ANDROID_WWW_DIR = path.join(ROOT, "android", "app", "src", "main", "assets", "www");
export const CATALOG_FILE = path.join(SHARED_DIR, "games-catalog.json");
export const ANDROID_CATALOG_FILE = path.join(ANDROID_WWW_DIR, "catalog.json");
export const ANDROID_REGIONS_FILE = path.join(ANDROID_WWW_DIR, "regions.json");

/** shared/ 是唯一源；手机端只是它的构建副本。 */
export function syncShared({ quiet = false } = {}) {
  const files = fs.readdirSync(SHARED_DIR).filter((name) => name.endsWith(".js"));
  fs.mkdirSync(ANDROID_SHARED_DIR, { recursive: true });
  for (const name of files) {
    fs.copyFileSync(path.join(SHARED_DIR, name), path.join(ANDROID_SHARED_DIR, name));
  }
  const copied = new Set(files);
  for (const name of fs.readdirSync(ANDROID_SHARED_DIR)) {
    if (name.endsWith(".js") && !copied.has(name)) fs.rmSync(path.join(ANDROID_SHARED_DIR, name));
  }
  if (!quiet) console.log("shared → android assets: " + files.join(", "));
  syncCatalog({ quiet });
  syncRegions({ quiet });
  return files;
}

/**
 * 区服表也进 APK：手机端原生侧（ServerRegions.kt）要按同一张表识别节点区域、解析区服，
 * 从 JS 侧复制过去的 regions.json 就是它的数据源，两边不会各写一套关键词。
 */
export function syncRegions({ quiet = false } = {}) {
  fs.writeFileSync(ANDROID_REGIONS_FILE, JSON.stringify(SERVER_REGION_DATA), "utf8");
  if (!quiet) console.log("区服表 → android assets: " + Object.keys(SERVER_REGION_DATA.games).length + " 款游戏");
  return SERVER_REGION_DATA;
}

/**
 * 内置游戏清单也要进 APK：只带 android 那一半。
 * 几百款 PC 游戏（含 Steam 热销榜）对手机没意义，塞进安装包只会变大。
 */
export function syncCatalog({ quiet = false } = {}) {
  if (!fs.existsSync(CATALOG_FILE)) {
    throw new Error("缺少 shared/games-catalog.json，请先运行 npm run build:catalog");
  }
  const data = JSON.parse(fs.readFileSync(CATALOG_FILE, "utf8"));
  const android = Array.isArray(data.android) ? data.android : [];
  const payload = { version: data.version || 1, generatedAt: data.generatedAt || "", android };
  fs.mkdirSync(path.dirname(ANDROID_CATALOG_FILE), { recursive: true });
  fs.writeFileSync(ANDROID_CATALOG_FILE, JSON.stringify(payload), "utf8");
  if (!quiet) console.log("游戏清单 → android assets: " + android.length + " 款手游");
  return android.length;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) syncShared();