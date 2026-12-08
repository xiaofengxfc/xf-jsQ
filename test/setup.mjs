import fs from "node:fs";
import os from "node:os";
import path from "node:path";

/**
 * 单测专用的数据目录。
 *
 * 必须在导入 `src/app.js` **之前**设置：数据目录是它在模块加载时就定下来的常量，
 * 之后再改环境变量没用。少了这一层，`updateSettings` 这类会被真正调用的单测
 * 会直接写进仓库里的 `data/settings.json`，开发本机的真实配置就被测试覆盖了。
 */
export const TEST_DATA_DIR = fs.mkdtempSync(path.join(os.tmpdir(), "xf-test-"));
process.env.XF_DATA_DIR = TEST_DATA_DIR;
process.on("exit", () => {
  try { fs.rmSync(TEST_DATA_DIR, { recursive: true, force: true }); } catch {}
});
