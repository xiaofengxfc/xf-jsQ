// 下载一份 GeoIP 数据库，供"随包内置"使用。
//
// 两个落点：
//   core/geoip.metadb                        → Windows 安装包（程序启动时复制进数据目录）
//   android/app/src/main/assets/geoip.metadb → Android APK（assets 里那份，Kotlin 侧复制）
//
// 用法：
//   node scripts/fetch-geoip.mjs                      # 默认 core/geoip.metadb
//   node scripts/fetch-geoip.mjs --android
//   node scripts/fetch-geoip.mjs <目标路径> --force
//
// 镜像列表与校验（体积 + 尾部 MMDB 标记）见 scripts/core-download.mjs。
// 这份库 8MB 上下、隔段时间就更新，所以不入库：由打包流水线每次重新取。

import fs from "node:fs";
import path from "node:path";
import { ensureGeoData, PROJECT_ROOT } from "./core-download.mjs";

const args = process.argv.slice(2);
const force = args.includes("--force");
const android = args.includes("--android");
const explicit = args.find((item) => !item.startsWith("--"));

const target = path.resolve(
  explicit
    ? explicit
    : android
      ? path.join(PROJECT_ROOT, "android", "app", "src", "main", "assets", "geoip.metadb")
      : path.join(PROJECT_ROOT, "core", "geoip.metadb")
);

fs.mkdirSync(path.dirname(target), { recursive: true });
// 已经有一份能用的就不重复下；要强制换成最新的加 --force。
if (force) fs.rmSync(target, { force: true });

try {
  const file = path.resolve(await ensureGeoData(path.dirname(target), (line) => console.log(line)));
  // 文件名固定是 geoip.metadb，这里只是防一手。
  if (file !== target) fs.renameSync(file, target);
  console.log("GeoIP 库就绪: " + target + "（" + fs.statSync(target).size + " 字节）");
} catch (error) {
  console.error("GeoIP 库准备失败: " + (error.message || error));
  process.exit(1);
}
