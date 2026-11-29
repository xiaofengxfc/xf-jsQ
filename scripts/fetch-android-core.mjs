import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const VERSION = "1.19.34";
const TARGET = path.join(ROOT, "android", "app", "src", "main", "jniLibs", "arm64-v8a", "libmihomo.so");
const URL = "https://github.com/MetaCubeX/mihomo/releases/download/v" + VERSION + "/mihomo-android-arm64-v8-v" + VERSION + ".gz";

if (fs.existsSync(TARGET) && fs.statSync(TARGET).size > 20 * 1024 * 1024) {
  console.log("mihomo Android core already present:", TARGET);
  process.exit(0);
}

fs.mkdirSync(path.dirname(TARGET), { recursive: true });
console.log("Downloading", URL);
const response = await fetch(URL, { redirect: "follow" });
if (!response.ok) throw new Error("mihomo download failed: HTTP " + response.status);
const compressed = Buffer.from(await response.arrayBuffer());
const binary = zlib.gunzipSync(compressed);
fs.writeFileSync(TARGET, binary, { mode: 0o755 });
console.log("Wrote", TARGET, (binary.length / 1024 / 1024).toFixed(1) + " MB");
