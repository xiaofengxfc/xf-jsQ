// 数据目录与 JSON 读写：app.js 和拆出去的模块共用，避免各自复制一份路径常量。
import fs from "node:fs";
import path from "node:path";
import { PROJECT_ROOT } from "./core.js";

export const DATA_DIR = process.env.XF_DATA_DIR ? path.resolve(process.env.XF_DATA_DIR) : path.join(PROJECT_ROOT, "data");
export const SETTINGS_FILE = path.join(DATA_DIR, "settings.json");
export const NODES_FILE = path.join(DATA_DIR, "nodes.json");
export const APP_LOG = path.join(DATA_DIR, "app.log");

export function readJson(file, fallback) {
  try { return JSON.parse(fs.readFileSync(file, "utf8")); } catch { return fallback; }
}

export function writeJson(file, value) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, JSON.stringify(value, null, 2), "utf8");
}
