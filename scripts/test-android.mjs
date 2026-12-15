// 跑 Android 端的 JVM 单测（`gradlew :app:testDebugUnitTest`）。
//
// 为什么要包一层：Android 构建依赖 JAVA_HOME 与 SDK 路径，这两样在不同机器上位置不一样，
// 直接敲 gradlew 的人经常卡在 "JAVA_HOME is not set" 或 "SDK location not found"。
// 这里按"环境变量 → 常见安装位置 → android/local.properties"的顺序找，找不到就把
// 该装什么写清楚，而不是甩一串 Gradle 报错。
//
// 用法：
//   npm run test:android
//   npm run test:android -- :app:assembleDebug

import { spawn } from "node:child_process";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const androidDir = path.join(root, "android");

function javaBinary(home) {
  return path.join(home, "bin", process.platform === "win32" ? "java.exe" : "java");
}

function javaHome() {
  if (process.env.JAVA_HOME && existsSync(javaBinary(process.env.JAVA_HOME))) {
    return process.env.JAVA_HOME;
  }
  if (process.platform !== "win32") return null;
  const candidates = [
    "D:\\android-tools",
    "C:\\Program Files\\Eclipse Adoptium",
    "C:\\Program Files\\Java",
    "C:\\Program Files\\Android\\Android Studio",
  ];
  for (const base of candidates) {
    if (!existsSync(base)) continue;
    for (const name of readdirSync(base)) {
      const dir = path.join(base, name);
      // Android Studio 自带的 JBR 目录名固定，其它按 jdk* / jbr 找。
      const targets = [dir, path.join(dir, "jbr")];
      for (const target of targets) {
        if (existsSync(javaBinary(target))) return target;
      }
    }
  }
  return null;
}

function sdkRoot() {
  for (const key of ["ANDROID_HOME", "ANDROID_SDK_ROOT"]) {
    const value = process.env[key];
    if (value && existsSync(value)) return value;
  }
  const localProperties = path.join(androidDir, "local.properties");
  if (existsSync(localProperties)) {
    for (const line of readFileSync(localProperties, "utf8").split(/\r?\n/)) {
      const match = /^sdk\.dir=(.+)$/.exec(line.trim());
      if (match) {
        const dir = match[1].replace(/\\\\/g, "\\").trim();
        if (existsSync(dir)) return dir;
      }
    }
  }
  return null;
}

const java = javaHome();
if (!java) {
  console.error("找不到 JDK。请安装 JDK 17+ 并设置 JAVA_HOME（本机可用 D:\\android-tools\\jdk-*）。");
  process.exit(2);
}
const sdk = sdkRoot();
if (!sdk) {
  console.error("找不到 Android SDK。请设置 ANDROID_HOME，或在 android/local.properties 里写 sdk.dir=...");
  process.exit(2);
}

const gradlew = path.join(androidDir, process.platform === "win32" ? "gradlew.bat" : "gradlew");
if (!existsSync(gradlew)) {
  console.error("找不到 Gradle wrapper: " + gradlew);
  process.exit(2);
}

const tasks = process.argv.slice(2);
if (!tasks.length) tasks.push(":app:testDebugUnitTest");

console.log("JAVA_HOME   = " + java);
console.log("ANDROID_HOME= " + sdk);
console.log("任务        = " + tasks.join(" "));

const env = { ...process.env, JAVA_HOME: java, ANDROID_HOME: sdk, ANDROID_SDK_ROOT: sdk };
const command =
  process.platform === "win32" ? process.env.ComSpec || "cmd.exe" : gradlew;
const args =
  process.platform === "win32"
    ? ["/c", gradlew, "--no-daemon", "--console=plain", ...tasks]
    : ["--no-daemon", "--console=plain", ...tasks];

const child = spawn(command, args, { cwd: androidDir, stdio: "inherit", env });
child.on("exit", (code) => process.exit(code ?? 1));
child.on("error", (error) => {
  console.error("启动 Gradle 失败: " + error.message);
  process.exit(1);
});
