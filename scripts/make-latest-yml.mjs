// 生成 electron-updater 能认的 latest.yml。
//
// 装着 0.7.5 的老用户，更新检查读的就是这个文件：它按 version 判断是否有新版，
// 按 sha512/size 校验下载到的安装包。字段对不上就"检测不到更新"或"下载后校验失败"。
//
// 用法：node scripts/make-latest-yml.mjs <安装包路径> [输出目录]

import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";

const installer = process.argv[2];
if (!installer || !fs.existsSync(installer)) {
  console.error("用法: node scripts/make-latest-yml.mjs <安装包路径> [输出目录]");
  process.exit(2);
}
const outDir = process.argv[3] || path.dirname(installer);
const fileName = path.basename(installer);
const data = fs.readFileSync(installer);

// electron-updater 期望的 sha512 是 base64（不是 hex）。
const sha512 = createHash("sha512").update(data).digest("base64");

// 版本号从文件名里取：XF-Accelerator-Setup-0.8.0.exe
const match = /-(\d+\.\d+\.\d+)\.exe$/i.exec(fileName);
if (!match) {
  console.error(`无法从文件名解析版本号: ${fileName}`);
  process.exit(1);
}
const version = match[1];

const yaml = [
  `version: ${version}`,
  "files:",
  `  - url: ${fileName}`,
  `    sha512: ${sha512}`,
  `    size: ${data.length}`,
  `path: ${fileName}`,
  `sha512: ${sha512}`,
  `releaseDate: '${new Date().toISOString()}'`,
  "",
].join("\n");

const target = path.join(outDir, "latest.yml");
fs.writeFileSync(target, yaml, "utf8");
console.log(`version=${version} size=${data.length} sha512=${sha512.slice(0, 16)}…`);
console.log(`写入 ${target}`);
