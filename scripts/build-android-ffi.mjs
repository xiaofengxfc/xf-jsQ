// 为 Android 构建 Rust 核心：交叉编译 .so + 生成 Kotlin 绑定。
//
// 用法：node scripts/build-android-ffi.mjs [abi]
// 产物：
//   android/app/src/main/jniLibs/<abi>/libxf_ffi.so
//   android/app/src/main/java/uniffi/xf_ffi/xf_ffi.kt
//
// 需要：rustup target add aarch64-linux-android、cargo install cargo-ndk、
//       以及 ANDROID_NDK_HOME 或 android/local.properties 里能解析到的 NDK。

import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const abi = process.argv[2] || "arm64-v8a";
const abiToTarget = {
  "arm64-v8a": "aarch64-linux-android",
  "armeabi-v7a": "armv7-linux-androideabi",
  "x86_64": "x86_64-linux-android",
};
const target = abiToTarget[abi];
if (!target) {
  console.error(`不支持的 ABI: ${abi}（可选 ${Object.keys(abiToTarget).join(" / ")}）`);
  process.exit(2);
}

const root = path.resolve(import.meta.dirname, "..");
const jniLibs = path.join(root, "android", "app", "src", "main", "jniLibs");
const kotlinOut = path.join(root, "android", "app", "src", "main", "java");

function run(command, args, extraEnv = {}) {
  console.log(`> ${command} ${args.join(" ")}`);
  execFileSync(command, args, {
    cwd: root,
    stdio: "inherit",
    env: { ...process.env, ...extraEnv },
  });
}

// 1. 交叉编译
run("cargo", ["ndk", "-t", abi, "-o", jniLibs, "build", "-p", "xf-ffi", "--release"]);

// 2. 生成 Kotlin 绑定。
//
// 从宿主构建产物生成，而不是从刚编译的 .so：workspace 的 release profile 开了
// `strip = true`，它会连 uniffi 的元数据符号一起剥掉（.so 里就查不到 metadata）。
// 两边的接口源码完全相同，绑定点自然一致。
//
// 文件名按平台区分：Windows 是 xf_ffi.dll，Linux/macOS 是 libxf_ffi.so/dylib。
// 发版流水线在 Ubuntu 上跑，写死 .dll 会直接找不到文件。
run("cargo", ["build", "-p", "xf-ffi"]);
const hostName = {
  win32: "xf_ffi.dll",
  darwin: "libxf_ffi.dylib",
}[process.platform] ?? "libxf_ffi.so";
const hostLibrary = path.join(root, "target", "debug", hostName);
if (!fs.existsSync(hostLibrary)) {
  console.error(`找不到宿主构建产物: ${hostLibrary}`);
  process.exit(1);
}
fs.mkdirSync(kotlinOut, { recursive: true });
run("cargo", [
  "run", "--quiet", "-p", "xf-ffi", "--bin", "uniffi-bindgen", "--",
  "generate", "--library", hostLibrary,
  "--language", "kotlin",
  "--no-format",
  "--out-dir", kotlinOut,
]);

// 3. 报告
const so = path.join(jniLibs, abi, "libxf_ffi.so");
const kt = path.join(kotlinOut, "uniffi", "xf_ffi", "xf_ffi.kt");
console.log("");
console.log(`Rust 核心: ${so} (${Math.round(fs.statSync(so).size / 1024)} KB)`);
console.log(`Kotlin 绑定: ${kt} (${Math.round(fs.statSync(kt).size / 1024)} KB)`);
