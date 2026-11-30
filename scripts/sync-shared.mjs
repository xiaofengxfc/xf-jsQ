import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

export const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
export const SHARED_DIR = path.join(ROOT, "shared");
export const ANDROID_SHARED_DIR = path.join(ROOT, "android", "app", "src", "main", "assets", "www", "shared");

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
  return files;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) syncShared();
