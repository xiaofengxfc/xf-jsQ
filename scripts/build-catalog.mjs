// 生成内置游戏清单：种子清单（主流网游/手游）+ Steam 热销榜 + 封面缩略图。
// 产物：
//   shared/games-catalog.json   电脑端与手机端共用的清单（唯一源）
//   public/game-covers/<id>.jpg 封面缩略图（230px 宽）
// 重新生成：npm run build:catalog（联网）；npm run build:catalog -- --offline 用缓存重建。
import fs from "node:fs";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { PC_GAMES, MOBILE_GAMES, STEAM_NAME_OVERRIDES, STEAM_CATEGORY_TAGS } from "./catalog/seed-games.mjs";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const CACHE = path.join(ROOT, ".cache", "catalog");
const COVERS = path.join(ROOT, "public", "game-covers");
const CATALOG_PATH = path.join(ROOT, "shared", "games-catalog.json");
const MAX_STEAM_GAMES = 500;

const TONES = ["#5b7cfa", "#3aa675", "#d8862c", "#b8568c", "#2f8fb3", "#7b61c9", "#c05a4a", "#4d8a2f"];
const SKIP_STEAM_NAME = /(soundtrack|supporter pack|bundle|season pass|skin pack|steam deck|steam controller|steam link|steamvr|wallpaper engine|demo|playtest|\bbeta\b|\bdlc\b)/i;

const offline = process.argv.includes("--offline");

function runPowerShell(script, args) {
  const result = spawnSync("powershell.exe", ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File", script, ...args], {
    encoding: "utf8",
    windowsHide: true,
    maxBuffer: 16 * 1024 * 1024,
  });
  if (result.stdout) process.stdout.write(result.stdout);
  if (result.stderr) process.stderr.write(result.stderr);
  if (result.status !== 0) throw new Error(path.basename(script) + " 执行失败，退出码 " + result.status);
}

function readJson(file) {
  // Steam 的接口偶尔带 UTF-8 BOM，JSON.parse 会直接报错，先去掉。
  return JSON.parse(fs.readFileSync(file, "utf8").replace(/^\uFEFF/, ""));
}

function ensureCache() {
  fs.mkdirSync(CACHE, { recursive: true });
  fs.mkdirSync(COVERS, { recursive: true });
  if (!offline) runPowerShell(path.join(ROOT, "scripts", "catalog", "fetch-steam.ps1"), ["-CacheDir", CACHE]);
}

function normalizeName(value) {
  return String(value || "")
    .toLowerCase()
    .replace(/[®™©]/g, "")
    .replace(/[（(][^）)]*[）)]/g, "")
    .replace(/[^a-z0-9\u4e00-\u9fa5]+/g, " ")
    .trim();
}

function shortOf(name) {
  const text = String(name || "").trim();
  if (!text) return "?";
  const ascii = text.match(/[A-Za-z0-9]+/);
  if (ascii && ascii[0].length >= 2) return ascii[0].slice(0, 3).toUpperCase();
  return text.slice(0, 2);
}

function toneOf(id) {
  let hash = 0;
  for (const char of String(id)) hash = (hash * 31 + char.codePointAt(0)) | 0;
  return TONES[Math.abs(hash) % TONES.length];
}

function unique(values) {
  return [...new Set((values || []).filter(Boolean).map(String))];
}

function iconFor(id, coversSet, iconsSet) {
  if (coversSet.has(id + ".jpg")) return "/game-covers/" + id + ".jpg";
  if (iconsSet.has(id + ".png")) return "/game-icons/" + id + ".png";
  return "";
}

function loadSteamGames() {
  const tagsPath = path.join(CACHE, "steam-tags.json");
  if (!fs.existsSync(tagsPath)) throw new Error("缺少 Steam 标签缓存，请先联网跑一次 npm run build:catalog");
  const tagNames = new Map(readJson(tagsPath).map((tag) => [Number(tag.tagid), String(tag.name)]));
  const games = [];
  const seen = new Set();
  for (let start = 0; start < 1000; start += 100) {
    const pagePath = path.join(CACHE, "steam-page-" + start + ".json");
    if (!fs.existsSync(pagePath)) break;
    let page;
    try { page = readJson(pagePath); } catch { continue; }
    const html = String(page.results_html || "");
    const items = [];
    const re = /<a[^>]*data-ds-appid="(\d+)"[^>]*data-ds-tagids="(\[[^\]]*\])"[\s\S]{0,4000}?<span class="title">([^<]+)<\/span>/g;
    let match;
    while ((match = re.exec(html))) items.push({ appid: Number(match[1]), tags: match[2], title: match[3] });
    // 老格式没有 data-ds-tagids：退回只抓 appid 与标题。
    if (!items.length) {
      const loose = /data-ds-appid="(\d+)"[\s\S]{0,4000}?<span class="title">([^<]+)<\/span>/g;
      while ((match = loose.exec(html))) items.push({ appid: Number(match[1]), tags: "[]", title: match[2] });
    }
    for (const item of items) {
      if (seen.has(item.appid)) continue;
      seen.add(item.appid);
      if (SKIP_STEAM_NAME.test(item.title)) continue;
      let tagIds = [];
      try { tagIds = JSON.parse(item.tags.replace(/&quot;/g, '"')); } catch {}
      let category = "其他";
      for (const [tagId, name] of STEAM_CATEGORY_TAGS) {
        if (tagIds.includes(tagId)) { category = name; break; }
      }
      const name = STEAM_NAME_OVERRIDES[item.appid] || item.title.trim();
      games.push({ id: "steam-" + item.appid, appid: item.appid, name, category, tag: tagNames.get(tagIds[0]) || "" });
      if (games.length >= MAX_STEAM_GAMES) return games;
    }
  }
  return games;
}

function buildPc(steamGames) {
  const coversSet = new Set(fs.existsSync(COVERS) ? fs.readdirSync(COVERS) : []);
  const iconsDir = path.join(ROOT, "public", "game-icons");
  const iconsSet = new Set(fs.existsSync(iconsDir) ? fs.readdirSync(iconsDir) : []);
  const list = [];
  const seenId = new Set();
  const seenAppId = new Set();
  const seenName = new Set();

  for (const seed of PC_GAMES) {
    const id = String(seed.id);
    if (seenId.has(id)) continue;
    seenId.add(id);
    if (seed.steamAppId) seenAppId.add(Number(seed.steamAppId));
    seenName.add(normalizeName(seed.name));
    const exeNames = unique(seed.exeNames || []);
    list.push({
      id,
      name: seed.name,
      short: seed.short || shortOf(seed.name),
      category: seed.category || "其他",
      tone: seed.tone || toneOf(id),
      platforms: ["pc"],
      steam: seed.steam === true,
      steamAppId: seed.steamAppId ? Number(seed.steamAppId) : null,
      steamFolders: unique(seed.steamFolders || []),
      exeNames,
      processes: unique(seed.processes || exeNames),
      domains: unique(seed.domains || []),
      pathHints: unique(seed.pathHints || []),
      aliases: unique(seed.aliases || []),
      icon: iconFor(id, coversSet, iconsSet),
      coverUrl: seed.coverUrl || "",
    });
  }

  for (const steam of steamGames) {
    if (seenAppId.has(steam.appid)) continue;
    if (seenId.has(steam.id)) continue;
    const normalized = normalizeName(steam.name);
    if (seenName.has(normalized)) continue;
    seenId.add(steam.id);
    seenAppId.add(steam.appid);
    seenName.add(normalized);
    list.push({
      id: steam.id,
      name: steam.name,
      short: shortOf(steam.name),
      category: steam.category,
      tone: toneOf(steam.id),
      platforms: ["pc"],
      steam: false,
      steamAppId: steam.appid,
      steamFolders: [],
      exeNames: [],
      processes: [],
      domains: [],
      pathHints: [],
      aliases: [],
      icon: iconFor(steam.id, coversSet, iconsSet),
    });
  }
  return list;
}

function buildAndroid() {
  const coversSet = new Set();
  const list = [];
  const seen = new Set();
  for (const seed of MOBILE_GAMES) {
    if (seen.has(seed.id)) continue;
    seen.add(seed.id);
    list.push({
      id: seed.id,
      name: seed.name,
      short: seed.short || shortOf(seed.name),
      category: seed.category || "其他",
      tone: seed.tone || toneOf(seed.id),
      platforms: ["android"],
      packages: unique(seed.packages || []),
      aliases: unique(seed.aliases || []),
      icon: "",
    });
  }
  return list;
}

function ensureCustomCovers(pcList) {
  if (offline) return;
  const jobs = [];
  for (const game of pcList) {
    if (!game.coverUrl) continue;
    const dst = path.join(CACHE, "custom", game.id + ".jpg");
    if (fs.existsSync(dst) && fs.statSync(dst).size > 1000) continue;
    jobs.push({ url: game.coverUrl, dst });
  }
  if (!jobs.length) return;
  fs.mkdirSync(path.join(CACHE, "custom"), { recursive: true });
  const planPath = path.join(CACHE, "custom-plan.json");
  fs.writeFileSync(planPath, JSON.stringify(jobs, null, 2), "utf8");
  runPowerShell(path.join(ROOT, "scripts", "catalog", "fetch-custom-covers.ps1"), ["-PlanPath", planPath]);
}

function coverPlan(pcList) {
  const jobs = [];
  for (const game of pcList) {
    const custom = path.join(CACHE, "custom", game.id + ".jpg");
    let src = fs.existsSync(custom) ? custom : "";
    if (!src) {
      if (!game.steamAppId) continue;
      src = path.join(CACHE, "steam-headers", game.steamAppId + ".jpg");
    }
    const dst = path.join(COVERS, game.id + ".jpg");
    if (!fs.existsSync(src)) continue;
    if (fs.existsSync(dst)) {
      const srcTime = fs.statSync(src).mtimeMs;
      const dstTime = fs.statSync(dst).mtimeMs;
      if (dstTime >= srcTime) continue;
    }
    jobs.push({ src, dst });
  }
  return jobs;
}

function writeCovers(pcList) {
  // 离线只是不抓新数据：缩图和写清单照跑，缓存补过封面后不用重新联网。
  const jobs = coverPlan(pcList);
  if (!jobs.length) return 0;
  fs.mkdirSync(CACHE, { recursive: true });
  const planPath = path.join(CACHE, "cover-plan.json");
  fs.writeFileSync(planPath, JSON.stringify(jobs, null, 2), "utf8");
  runPowerShell(path.join(ROOT, "scripts", "catalog", "resize-covers.ps1"), ["-PlanPath", planPath]);
  return jobs.length;
}

ensureCache();
const steamGames = loadSteamGames();
const pc = buildPc(steamGames);
ensureCustomCovers(pc);
const resized = writeCovers(pc);
// 封面写完后再定一次 icon，避免首轮生成时图标字段为空。
const coversSet = new Set(fs.existsSync(COVERS) ? fs.readdirSync(COVERS) : []);
const iconsSet = new Set(fs.existsSync(path.join(ROOT, "public", "game-icons")) ? fs.readdirSync(path.join(ROOT, "public", "game-icons")) : []);
for (const game of pc) game.icon = iconFor(game.id, coversSet, iconsSet);

const android = buildAndroid();
const catalog = {
  version: 1,
  generatedAt: new Date().toISOString(),
  source: "seed + steam global top sellers (cc=cn)",
  stats: {
    pc: pc.length,
    pcSeed: PC_GAMES.length,
    pcSteam: pc.length - PC_GAMES.filter((game) => pc.some((item) => item.id === game.id)).length,
    android: android.length,
    covers: coversSet.size,
  },
  pc,
  android,
};
fs.mkdirSync(path.dirname(CATALOG_PATH), { recursive: true });
fs.writeFileSync(CATALOG_PATH, JSON.stringify(catalog), "utf8");
const sizeKb = Math.round(fs.statSync(CATALOG_PATH).size / 1024);
console.log("清单已生成: " + path.relative(ROOT, CATALOG_PATH) + " (" + sizeKb + " KB)");
console.log("  PC " + pc.length + " 款（种子 " + catalog.stats.pcSeed + "），手游 " + android.length + " 款，封面 " + coversSet.size + " 张（本轮新生成 " + resized + "）");
const withExe = pc.filter((game) => game.processes.length).length;
const withSteam = pc.filter((game) => game.steamAppId).length;
console.log("  有进程名 " + withExe + " 款，可按 Steam appid 识别 " + withSteam + " 款，其余靠安装目录/手动指定");