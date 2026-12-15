import path from "node:path";
import { ensureCore, ensureGeoData, ensureWintun, PROJECT_ROOT } from "./core-download.mjs";
import { ensureGeosite } from "./fetch-geosite.mjs";

try {
  const coreFile = await ensureCore((line) => console.log(line));
  console.log("mihomo 内核就绪:", coreFile);
  // TUN 模式要 wintun.dll 跟内核放在一起。以前这一步只在程序运行时才做，
  // 打包机上的 core/ 就没有这个 DLL，打出来的安装包一开 TUN 就失败。
  if (process.platform === "win32") {
    const dll = await ensureWintun((line) => console.log(line));
    console.log("Wintun 驱动就绪:", dll);
  }
  // GeoIP 库也随包内置：安装包把它装进 core/，程序启动时复制到数据目录。
  // 缺了这份，全新安装的机器上规则代理只能按域名分流，IP 直连的目标全走境外节点。
  const geo = await ensureGeoData(path.join(PROJECT_ROOT, "core"), (line) => console.log(line));
  console.log("GeoIP 库就绪:", geo);
  // GeoSite 库同样随包内置：规则代理用 GEOSITE,cn 兜底国内域名，DNS 分流也按它开关。
  const geosite = await ensureGeosite(path.join(PROJECT_ROOT, "core", "geosite.dat"));
  console.log("GeoSite 库就绪:", geosite);
  console.log("项目目录:", PROJECT_ROOT);
} catch (error) {
  console.error("内核准备失败:", error.message);
  process.exit(1);
}
