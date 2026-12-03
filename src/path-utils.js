// 平台无关的路径工具。
// path.basename 在 Linux 上只认 "/"，遇到 "D:\\Games\\Foo\\FooGame.exe" 会原样返回，
// 而 CI 在 Linux 上跑 Windows 路径的测试，两端结果必须一致。
export function baseNameOf(value) {
  const text = String(value || "").trim().replace(/^"|"$/g, "");
  if (!text) return "";
  const parts = text.split(/[\\/]+/);
  return parts[parts.length - 1] || "";
}
