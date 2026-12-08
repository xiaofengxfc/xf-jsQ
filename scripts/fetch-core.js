import { ensureCore, ensureWintun, PROJECT_ROOT } from "../src/core.js";

try {
  const path = await ensureCore((line) => console.log(line));
  console.log("mihomo 内核就绪:", path);
  // TUN 模式要 wintun.dll 跟内核放在一起。以前这一步只在程序运行时才做，
  // 打包机上的 core/ 就没有这个 DLL，打出来的安装包一开 TUN 就失败。
  if (process.platform === "win32") {
    const dll = await ensureWintun((line) => console.log(line));
    console.log("Wintun 驱动就绪:", dll);
  }
  console.log("项目目录:", PROJECT_ROOT);
} catch (error) {
  console.error("内核准备失败:", error.message);
  process.exit(1);
}
