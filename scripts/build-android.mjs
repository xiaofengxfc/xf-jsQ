import { spawnSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const ANDROID = path.join(ROOT, "android");
const wrapper = process.platform === "win32" ? "gradlew.bat" : "./gradlew";
const args = ["assembleRelease", ...process.argv.slice(2)];
const result = spawnSync(wrapper, args, { cwd: ANDROID, stdio: "inherit", shell: process.platform === "win32" });
process.exit(result.status ?? 1);
