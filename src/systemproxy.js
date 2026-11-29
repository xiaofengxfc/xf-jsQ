import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const KEY = "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings";
const REFRESH_SCRIPT = [
  "Add-Type -Namespace WinInet -Name Native -MemberDefinition '",
  '[DllImport("wininet.dll", SetLastError = true)] public static extern bool InternetSetOption(IntPtr h, int o, IntPtr b, int l);',
  "';",
  "[WinInet.Native]::InternetSetOption([IntPtr]::Zero, 39, [IntPtr]::Zero, 0) | Out-Null;",
  "[WinInet.Native]::InternetSetOption([IntPtr]::Zero, 37, [IntPtr]::Zero, 0) | Out-Null;",
].join(" ");

function reg(args) {
  return spawnSync("reg", args, { encoding: "utf8", windowsHide: true, timeout: 15000 });
}

function readValue(name) {
  const result = reg(["query", KEY, "/v", name]);
  if (result.status !== 0) return null;
  const match = String(result.stdout).match(new RegExp(name + "\\s+(REG_\\w+)\\s+(.*)"));
  return match ? { type: match[1], value: match[2].trim() } : null;
}

export function getSystemProxy() {
  const enabled = readValue("ProxyEnable");
  const server = readValue("ProxyServer");
  return {
    enabled: enabled ? enabled.value === "0x1" : false,
    server: server ? server.value : "",
  };
}

export function backupSystemProxy(dataDir) {
  const file = path.join(dataDir, "proxy-backup.json");
  if (fs.existsSync(file)) return;
  const backup = {
    ProxyEnable: readValue("ProxyEnable"),
    ProxyServer: readValue("ProxyServer"),
    ProxyOverride: readValue("ProxyOverride"),
  };
  fs.mkdirSync(dataDir, { recursive: true });
  fs.writeFileSync(file, JSON.stringify(backup, null, 2), "utf8");
}

export function setSystemProxy(server, bypass = "localhost;127.*;10.*;172.16.*;172.17.*;172.18.*;172.19.*;172.20.*;172.21.*;172.22.*;172.23.*;172.24.*;172.25.*;172.26.*;172.27.*;172.28.*;172.29.*;172.30.*;172.31.*;192.168.*;<local>") {
  reg(["add", KEY, "/v", "ProxyEnable", "/t", "REG_DWORD", "/d", "1", "/f"]);
  reg(["add", KEY, "/v", "ProxyServer", "/t", "REG_SZ", "/d", server, "/f"]);
  reg(["add", KEY, "/v", "ProxyOverride", "/t", "REG_SZ", "/d", bypass, "/f"]);
  refresh();
  return getSystemProxy();
}

export function clearSystemProxy(dataDir) {
  const file = path.join(dataDir, "proxy-backup.json");
  if (fs.existsSync(file)) {
    try {
      const backup = JSON.parse(fs.readFileSync(file, "utf8"));
      for (const name of ["ProxyEnable", "ProxyServer", "ProxyOverride"]) {
        const item = backup[name];
        if (!item) continue;
        reg(["add", KEY, "/v", name, "/t", item.type, "/d", item.value, "/f"]);
      }
      fs.rmSync(file, { force: true });
      refresh();
      return;
    } catch {}
  }
  reg(["add", KEY, "/v", "ProxyEnable", "/t", "REG_DWORD", "/d", "0", "/f"]);
  refresh();
}

function refresh() {
  spawnSync("powershell", ["-NoProfile", "-NonInteractive", "-Command", REFRESH_SCRIPT], {
    windowsHide: true,
    timeout: 20000,
  });
}
