// 更新日志整理：electron-updater 给的 releaseNotes 是一段 markdown（GitHub 自动生成的
// 提交列表或手写段落），弹窗和「更新」页都要一份人能读的文本 + 逐条列表。
// 这里不依赖 electron，方便单测直接覆盖。
const LINK = /\[([^\]]+)\]\([^)]*\)/g;
/** GitHub 自动生成行的附注："by @user in https://…/pull/12"，对"这次改了什么"没有信息量。 */
const GITHUB_TRAILER = /\s+by\s+@[\w-]+\s+in\s+https?:\/\/\S+/gi;
const BARE_URL = /https?:\/\/\S+/g;
/** GitHub 的模板页脚，只有链接没有内容。 */
const BOILERPLATE = /^full changelog\b/i;

export function stripMarkdown(text) {
  const cleaned = String(text || "")
    .replace(/\r\n?/g, "\n")
    .replace(/<[^>]+>/g, "")
    .replace(/!\[[^\]]*\]\([^)]*\)/g, "")
    .replace(LINK, "$1")
    .replace(/^#{1,6}\s*/gm, "")
    .replace(/\*\*/g, "")
    .replace(/__/g, "")
    .replace(/^\s*[-*+]\s+/gm, "• ")
    .replace(GITHUB_TRAILER, "")
    .replace(BARE_URL, "");
  const lines = cleaned.split("\n").map((line) => line.replace(/[ \t]+/g, " ").trim());
  const kept = lines.filter((line) => !BOILERPLATE.test(line.replace(/^•\s*/, "").trim()));
  return kept.join("\n").replace(/\n{3,}/g, "\n\n").trim();
}

/** releaseNotes 可能是字符串，也可能是 electron-updater 的 [{ version, note }]。 */
export function normalizeNotes(releaseNotes) {
  if (!releaseNotes) return "";
  if (Array.isArray(releaseNotes)) {
    return releaseNotes
      .map((item) => stripMarkdown(typeof item === "string" ? item : item?.note || ""))
      .filter(Boolean)
      .join("\n\n");
  }
  return stripMarkdown(releaseNotes);
}

/**
 * 更新日志 → 逐条列表 [{ bullet, text }]。
 * markdown 的列表项（- * +）在清洗时变成行首「•」，这里还原成结构，
 * 弹窗与页面就不用各自再猜一遍格式。
 */
export function changelogItems(releaseNotes) {
  const text = normalizeNotes(releaseNotes);
  if (!text) return [];
  return text
    .split(/\n+/)
    .map((line) => line.trim())
    .filter(Boolean)
    .map((line) => (line.startsWith("•") ? { bullet: true, text: line.replace(/^•\s*/, "").trim() } : { bullet: false, text: line }))
    .filter((item) => item.text);
}

export function formatBytes(bytes) {
  const value = Number(bytes);
  if (!Number.isFinite(value) || value <= 0) return "";
  if (value >= 1024 * 1024 * 1024) return (value / (1024 * 1024 * 1024)).toFixed(2) + " GB";
  if (value >= 1024 * 1024) return (value / (1024 * 1024)).toFixed(1) + " MB";
  return Math.max(1, Math.round(value / 1024)) + " KB";
}

export function formatReleaseDate(value) {
  if (!value) return "";
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return "";
  const pad = (number) => String(number).padStart(2, "0");
  return date.getFullYear() + "-" + pad(date.getMonth() + 1) + "-" + pad(date.getDate());
}

/**
 * 检测到新版本时弹窗的正文：版本、发布时间、包体积，再逐条列出这个版本更新了什么。
 * 以前这里只把整段 release notes 塞进 detail，缩成一坨，用户看不出这次到底改了什么。
 */
export function updateDialogDetail({ version, releaseDate, releaseNotes, items, size } = {}) {
  const list = Array.isArray(items) ? items : changelogItems(releaseNotes);
  const date = formatReleaseDate(releaseDate);
  const lines = ["新版本 v" + (version || "--") + " 已经可以更新" + (date ? "（发布于 " + date + "）" : "") + "。"];
  const bytes = formatBytes(size);
  if (bytes) lines.push("安装包约 " + bytes + "。");
  lines.push("", "更新日志");
  if (list.length) {
    for (const item of list) lines.push((item.bullet ? "· " : "") + item.text);
  } else {
    lines.push("· 本次更新包含稳定性改进与细节优化。");
  }
  return lines.join("\n").trim();
}
