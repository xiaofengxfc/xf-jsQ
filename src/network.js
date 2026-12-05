// 网络类型识别：浏览器给不出「Wi-Fi / 有线 / 移动网络」的区别
// （电脑端 navigator.connection 只有 effectiveType="4g" 这种网络质量），
// 所以由本机的物理网卡判断，页面只负责显示。
import os from "node:os";
import { spawn } from "node:child_process";

/** 虚拟网卡：TUN/TAP/虚拟机/组网工具都不能算成用户的真实上网链路。 */
const VIRTUAL_HINTS = /(virtual|hyper-v|vmware|virtualbox|loopback|tap-|tap adapter|wintun|mihomo|tailscale|zerotier|wireguard|openvpn|\bvpn\b|wan miniport|wi-fi direct|microsoft wi-fi|bluetooth device|npcap)/i;

/**
 * 本机隧道网卡（含本程序自己拉起的 TUN）。
 * mihomo 的 TUN 网卡默认叫 Meta（被占用时叫 Meta 2…），这是 net interface 的名字，
 * 不在 VIRTUAL_HINTS 里，但它出现的时机正好是"刚连上加速"——算进网络指纹就等于
 * 每连一次都判定成"换网"，自愈会反复重建，最后以"多次自动恢复失败"收场：
 * 用户看到的就是打开全局代理后自己关掉了。
 */
const TUNNEL_HINTS = /(^meta(\s*\d+)?$|mihomo|clash|\btun\d*|\btap\d*|wintun|wireguard|openvpn|\bvpn\b|utun\d*)/i;

/** 隧道/虚拟网卡自己的地址段：198.18.0.0/15 是 mihomo 的 fake-ip 段，169.254 是未连接的 APIPA。 */
const TUNNEL_ADDRESS = /^(198\.1[89]\.|169\.254\.)/;

export function isTunnelInterface(name) {
  return TUNNEL_HINTS.test(String(name || ""));
}

/** 判断一个 IPv4 地址是否属于隧道/虚拟网卡（不该参与"换网"判定）。 */
export function isTunnelAddress(address) {
  return TUNNEL_ADDRESS.test(String(address || ""));
}

/** 取当前在用的默认路由：Windows 的 TUN 会加 0.0.0.0/1 与 128.0.0.0/1，这里一起算上。 */
const ADAPTER_SCRIPT = [
  "$ErrorActionPreference='SilentlyContinue';",
  "[Console]::OutputEncoding=[System.Text.Encoding]::UTF8;",
  "$patterns=@('0.0.0.0/0','0.0.0.0/1','128.0.0.0/1');",
  "$metrics=@{};",
  "foreach($r in @(Get-NetRoute -AddressFamily IPv4)){",
  "  if($patterns -contains $r.DestinationPrefix){",
  "    $i=[int]$r.InterfaceIndex; $m=[int]$r.RouteMetric+[int]$r.InterfaceMetric;",
  "    if(-not $metrics.ContainsKey($i) -or $m -lt $metrics[$i]){ $metrics[$i]=$m }",
  "  }",
  "}",
  "$list=@();",
  "foreach($a in @(Get-NetAdapter)){",
  "  $i=[int]$a.ifIndex; $m=99999;",
  "  if($metrics.ContainsKey($i)){ $m=$metrics[$i] }",
  "  $list += [pscustomobject]@{",
  "    desc=[string]$a.InterfaceDescription; media=[string]$a.PhysicalMediaType;",
  "    mediaType=[string]$a.MediaType; metric=$m; status=[string]$a.Status",
  "  }",
  "}",
  "if($list.Count -eq 0){ '[]' } else { $list | ConvertTo-Json -Compress }",
].join(" ");

/**
 * PhysicalMediaType / MediaType → 类型。
 * 判定顺序有讲究：蓝牙 PAN 的 MediaType 也是 802.3，必须先判蓝牙；
 * 蜂窝网卡的介质叫 "Wireless WAN"，含 wireless，必须排在通用 wireless 之前。
 */
export function classifyMedia(media) {
  const text = String(media || "").toLowerCase();
  if (!text) return "";
  if (text.includes("bluetooth")) return "bluetooth";
  if (text.includes("802.11") || text.includes("wi-fi") || text.includes("wifi") || text.includes("wlan")) return "wifi";
  if (text.includes("wwan") || text.includes("wireless wan") || text.includes("mobile") || text.includes("broadband") || text.includes("cellular")) return "cellular";
  if (text.includes("802.3") || text.includes("ethernet")) return "ethernet";
  if (text.includes("wireless")) return "wifi";
  return "";
}

export function classifyAdapter(adapter) {
  if (!adapter) return "";
  return classifyMedia(adapter.media) || classifyMedia(adapter.mediaType);
}

/** 解析 PowerShell 的输出：单个结果时 ConvertTo-Json 返回对象，不是数组。 */
export function parseAdapterList(output) {
  const text = String(output || "").replace(/^\uFEFF/, "").trim();
  if (!text) return [];
  try {
    const value = JSON.parse(text);
    return Array.isArray(value) ? value : [value];
  } catch {
    return [];
  }
}

/**
 * 挑当前在用的物理网卡：排除 TUN/TAP/虚拟机，再按默认路由度量排序。
 * 开着 TUN 时系统里会多一张虚拟网卡，不排除掉就会把「有线网络」判错。
 */
export function pickAdapter(adapters) {
  const list = (Array.isArray(adapters) ? adapters : [])
    .filter((item) => item && String(item.status || "Up").toLowerCase() === "up")
    .filter((item) => !VIRTUAL_HINTS.test(String(item.desc || "")))
    .map((item) => ({
      type: classifyAdapter(item),
      desc: String(item.desc || ""),
      metric: Number.isFinite(Number(item.metric)) ? Number(item.metric) : 99999,
    }))
    .filter((item) => item.type);
  if (!list.length) return null;
  list.sort((left, right) => left.metric - right.metric);
  return list[0];
}

/** PowerShell 不可用时的兜底：按网卡名猜（Windows 的中文名就是 WLAN / 以太网）。 */
export function pickFromInterfaces(interfaces) {
  const names = Object.entries(interfaces || {})
    .filter(([, list]) => (list || []).some((item) => item && !item.internal && (item.family === "IPv4" || item.family === 4)))
    .map(([name]) => name)
    .filter((name) => !VIRTUAL_HINTS.test(name) && !isTunnelInterface(name));
  if (!names.length) return null;
  const wifi = names.find((name) => /wi-?fi|wlan|wireless/i.test(name));
  if (wifi) return { type: "wifi", adapter: wifi };
  const wired = names.find((name) => /ethernet|以太网|^eth\d/i.test(name));
  if (wired) return { type: "ethernet", adapter: wired };
  return { type: "unknown" };
}

function runPowerShell(script, timeoutMs = 8000) {
  return new Promise((resolve) => {
    if (process.platform !== "win32") return resolve("");
    let child = null;
    let settled = false;
    const finish = (value) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      resolve(value);
    };
    const timer = setTimeout(() => {
      try { child?.kill(); } catch {}
      finish("");
    }, timeoutMs);
    try {
      child = spawn("powershell", ["-NoProfile", "-NonInteractive", "-Command", script], {
        windowsHide: true,
        stdio: ["ignore", "pipe", "ignore"],
      });
    } catch {
      finish("");
      return;
    }
    let output = "";
    child.stdout.setEncoding("utf8");
    child.stdout.on("data", (chunk) => { output += chunk; });
    child.on("error", () => finish(""));
    child.on("close", () => finish(output));
  });
}

/** 识别当前网络类型；永远返回一个对象，识别不出就是 unknown。 */
export async function detectNetwork() {
  const picked = pickAdapter(parseAdapterList(await runPowerShell(ADAPTER_SCRIPT)));
  if (picked) return { type: picked.type, adapter: picked.desc, source: "adapter" };
  const fallback = pickFromInterfaces(os.networkInterfaces());
  return fallback ? { ...fallback, source: "interface" } : { type: "unknown", source: "none" };
}

/**
 * 网络指纹：类型 + 网卡 + 本机 IPv4。
 * 换 Wi-Fi / 拔网线 / 切热点时，即使网卡名没变，IPv4 也会变，
 * 用它来判断"网络换了，TUN 需要重建"。
 *
 * 但隧道网卡的地址必须排除：TUN 一建立（连上加速）就多一个 IPv4，
 * 指纹随之变化会被误判成"换网"，自愈反复重建连接，最后放弃并把全局代理关掉。
 */
export function networkFingerprint(value, interfaces = os.networkInterfaces()) {
  const type = String(value?.type || "");
  const adapter = String(value?.adapter || "");
  const ips = [];
  for (const [name, list] of Object.entries(interfaces || {})) {
    if (isTunnelInterface(name)) continue;
    for (const item of list || []) {
      if (!item || item.internal) continue;
      if (item.family !== "IPv4" && item.family !== 4) continue;
      const address = String(item.address || "");
      if (!address || isTunnelAddress(address)) continue;
      ips.push(address);
    }
  }
  ips.sort();
  return [type, adapter, ips.join(",")].filter(Boolean).join("|");
}

/**
 * 后台定时刷新网络类型：/api/status 每 2 秒被轮询一次，
 * 不能每次都去启一个 PowerShell，所以状态只读缓存，识别在后台跑。
 */
export class NetworkMonitor {
  constructor({ intervalMs = 20000, detect = detectNetwork, fingerprint = networkFingerprint } = {}) {
    this.intervalMs = intervalMs;
    this.detect = detect;
    this.fingerprint = fingerprint;
    this.value = null;
    this.pending = null;
    this.timer = null;
    this.finger = "";
    /** 网络变化回调：换 Wi-Fi / 拔网线时通知上层重建连接。 */
    this.onChange = null;
  }

  refresh() {
    if (this.pending) return this.pending;
    this.pending = Promise.resolve()
      .then(() => this.detect())
      .catch(() => null)
      .then((value) => {
        if (value) {
          const previous = this.value;
          const before = this.finger;
          const next = String(this.fingerprint(value) || "");
          this.value = value;
          this.finger = next;
          // 第一次识别只记指纹，不算"网络变化"，否则程序一启动就会白重连一次。
          if (previous && before && next && before !== next) {
            try { this.onChange?.(value, previous); } catch {}
          }
        }
        this.pending = null;
        return this.value;
      });
    return this.pending;
  }

  current() {
    return this.value;
  }

  start() {
    if (this.timer) return this;
    this.refresh();
    this.timer = setInterval(() => this.refresh(), this.intervalMs);
    this.timer.unref?.();
    return this;
  }

  stop() {
    if (this.timer) clearInterval(this.timer);
    this.timer = null;
  }
}
