import { ensureCore, corePath, PROJECT_ROOT } from "../src/core.js";

try {
  const path = await ensureCore((line) => console.log(line));
  console.log("mihomo 内核就绪:", path);
  console.log("项目目录:", PROJECT_ROOT);
} catch (error) {
  console.error("内核准备失败:", error.message);
  process.exit(1);
}
