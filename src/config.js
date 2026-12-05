import YAML from "yaml";
import { sanitizeProxy } from "./protocols.js";

const PRIVATE_RULES = [
  "IP-CIDR,127.0.0.0/8,DIRECT,no-resolve",
  "IP-CIDR,10.0.0.0/8,DIRECT,no-resolve",
  "IP-CIDR,172.16.0.0/12,DIRECT,no-resolve",
  "IP-CIDR,192.168.0.0/16,DIRECT,no-resolve",
  "IP-CIDR,100.64.0.0/10,DIRECT,no-resolve",
  "IP-CIDR6,fc00::/7,DIRECT,no-resolve",
  "IP-CIDR6,fe80::/10,DIRECT,no-resolve",
  "DOMAIN-SUFFIX,local,DIRECT",
  "DOMAIN-SUFFIX,lan,DIRECT",
  "DOMAIN,localhost,DIRECT",
];

function buildDns(settings, tunEnabled) {
  // DNS 端口可被上一轮残留的内核占用，这里允许指定，用 0.0.0.0 只在 TUN 时需要。
  const dnsPort = Number(settings.dnsPort) || 1053;
  return {
    enable: true,
    listen: tunEnabled ? "0.0.0.0:" + dnsPort : "127.0.0.1:" + dnsPort,
    ipv6: false,
    "enhanced-mode": tunEnabled ? "fake-ip" : "redir-host",
    "fake-ip-range": "198.18.0.1/16",
    "fake-ip-filter": [
      "*.lan",
      "*.local",
      "+.msftconnecttest.com",
      "+.msftncsi.com",
      "localhost.ptlogin2.qq.com",
      "+.stun.*.*",
    ],
    "default-nameserver": ["223.5.5.5", "119.29.29.29"],
    "proxy-server-nameserver": ["223.5.5.5", "119.29.29.29"],
    nameserver: ["https://dns.alidns.com/dns-query", "https://doh.pub/dns-query"],
  };
}

function offlineRules() {
  return [
    "DOMAIN-SUFFIX,msftconnecttest.com,DIRECT",
    "DOMAIN-SUFFIX,msftncsi.com,DIRECT",
  ];
}

// 开着全局代理下载游戏更新/商店资源时，这些 CDN 没必要绕到国外节点：
// 国内本来就有 Steam 的下载节点，直连反而更快。
const STEAM_DOWNLOAD_RULES = [
  "DOMAIN-SUFFIX,steamcontent.com,DIRECT",
  "DOMAIN-SUFFIX,steamstatic.com,DIRECT",
  "DOMAIN-SUFFIX,steamcdn-a.akamaihd.net,DIRECT",
  "DOMAIN-SUFFIX,steampipe.akamaized.net,DIRECT",
];

// 游戏进程白名单：选中游戏的 profile 进程优先，其次用户在设置里自定义的进程。
function profileProcesses(profile, settings) {
  const fromProfile = profile && Array.isArray(profile.processes) ? profile.processes : [];
  const fromSettings = Array.isArray(settings.gameProcesses) ? settings.gameProcesses : [];
  return [...new Set([...fromProfile, ...fromSettings].map((name) => String(name || "").trim()).filter(Boolean))];
}

/**
 * 组内顺序：本区服节点排在前面，其它节点留在后面。
 * 顺序不是装饰——按区服加速时，内核第一次选线路和用户手动翻列表都按这个顺序看，
 * 区服外的节点排在后面就不会被误当成同区线路（仍然可选，只是不主动选）。
 */
export function regionFirst(names, regionNames) {
  const preferred = Array.isArray(regionNames) ? regionNames.filter((name) => names.includes(name)) : [];
  const unique = [...new Set(preferred)];
  return [...unique, ...names.filter((name) => !unique.includes(name))];
}

/**
 * 按安装目录分流：启动器（Steam / WeGame / 启动器壳）最终拉起哪个 exe，
 * 进程名往往和清单里写的不一样，只靠 PROCESS-NAME 就漏掉，游戏流量掉回 DIRECT。
 * 这里给每个游戏目录生成一条通配规则，目录下的任何可执行文件都算这个游戏。
 */
export function profilePathRules(profile) {
  const dirs = profile && Array.isArray(profile.dirs) ? profile.dirs : [];
  // 先统一斜杠再去重：D:/Games/X 与 D:\Games\X\ 是同一个目录，不能生成两条规则。
  const normalized = [];
  for (const item of dirs) {
    const dir = String(item || "").trim().replace(/\//g, "\\").replace(/\\+$/, "");
    if (!dir) continue;
    if (!normalized.includes(dir)) normalized.push(dir);
  }
  return normalized.map((dir) => "PROCESS-PATH-WILDCARD," + dir + "\\*,GAME");
}

/**
 * 规则由"从哪个页面点的加速"决定，不再由设置项决定：
 * - 代理页 / 控制中心磁贴：globalProxy=true，除私网外全部走 GAME；
 * - 游戏页：只把该游戏的进程与域名送进 GAME，其余一律 DIRECT。
 * 之前游戏页也用 MATCH,GAME 收尾，等于非游戏流量一起被代理，
 * 表现就是"只选了一个游戏，整机都在加速"。
 */
function buildRules(settings) {
  const rules = [];
  const profile = settings.profile;

  if (settings.globalProxy) {
    rules.push(...PRIVATE_RULES);
    rules.push(...offlineRules());
    // 国内直连（默认开）：全局代理只代理真正需要的境外流量。
    // 之前全局代理把下载/国内站点也塞进节点，几百 KB/s 的节点带宽就是下载慢的原因。
    // 设置里关掉 splitChina 就恢复「所有流量都走节点」。
    if (settings.splitChina !== false) {
      rules.push(...STEAM_DOWNLOAD_RULES);
      rules.push("GEOIP,CN,DIRECT");
    }
    rules.push("MATCH,GAME");
    return rules;
  }

  // 私网与探测域名先判定：游戏客户端做局域网联机时不该被卷进代理。
  rules.push(...PRIVATE_RULES);
  rules.push(...offlineRules());
  for (const name of profileProcesses(profile, settings)) rules.push("PROCESS-NAME," + name + ",GAME");
  rules.push(...profilePathRules(profile));
  if (profile) {
    for (const domain of profile.domains || []) rules.push("DOMAIN-SUFFIX," + domain + ",GAME");
  }
  rules.push("MATCH,DIRECT");
  return rules;
}

export function buildMihomoConfig(options) {
  const {
    nodes,
    mode = "system",
    testUrl = "https://www.gstatic.com/generate_204",
    settings = {},
  } = options;
  if (!Array.isArray(nodes) || nodes.length === 0) throw new Error("没有可用节点，无法生成配置");
  // 兜底清洗：老缓存里可能留着内核不认的代理，混进去会让整份配置校验失败。
  const usable = [];
  const rejected = [];
  for (const node of nodes) {
    const checked = sanitizeProxy(node.proxy);
    if (checked.error) {
      rejected.push({ name: node.name, message: checked.error });
      continue;
    }
    usable.push({ ...node, proxy: checked.proxy });
  }
  if (!usable.length) throw new Error("没有可用节点，全部被内核拒绝:" + rejected.map((item) => item.name + "(" + item.message + ")").join("；"));
  const config = buildConfigWith(usable, { mode, testUrl, settings });
  // 把被丢弃的节点挂到配置对象上，调用方可以据此写日志/提示，不必重复计算。
  Object.defineProperty(config, "rejectedNodes", { value: rejected, enumerable: false });
  return config;
}

function buildConfigWith(nodes, options) {
  const { mode = "system", testUrl = "https://www.gstatic.com/generate_204", settings = {} } = options;
  const names = nodes.map((node) => node.name);
  const tunEnabled = mode === "tun";
  const controlPort = Number(settings.controlPort) || 9090;
  const mixedPort = Number(settings.mixedPort) || 7890;
  const secret = settings.secret || "";
  const config = {
    "mixed-port": mixedPort,
    "allow-lan": false,
    "bind-address": "127.0.0.1",
    mode: "rule",
    "log-level": settings.logLevel || "info",
    "external-controller": "127.0.0.1:" + controlPort,
    secret,
    ipv6: false,
    "unified-delay": true,
    "tcp-concurrent": true,
    // strict 只在进程规则真正需要时才查进程；always 会给每个连接都做一次查询，
    // TUN 下连接多（下载、游戏）时代价明显。
    "find-process-mode": settings.findProcessMode || "strict",
    profile: { "store-selected": true, "store-fake-ip": true },
    dns: buildDns(settings, tunEnabled),
    tun: {
      enable: tunEnabled,
      stack: settings.tunStack || "mixed",
      "auto-route": true,
      "auto-detect-interface": true,
      "strict-route": false,
      "dns-hijack": ["any:53"],
      // 和 mihomo 的默认值保持一致（9000）：比 1500 更不容易让隧道里的大包二次分片。
      mtu: Number(settings.tunMtu) || 9000,
    },
    proxies: nodes.map((node) => node.proxy),
    "proxy-groups": [
      {
        // AUTO 只是"没有手动选节点"时的兜底分组，由应用侧测速来决定选谁。
        // 这里坚决不能用 url-test：内核会对全部节点做健康检查，启动时和每 5 分钟
        // 各扫一遍，既和应用的测速互相打架（刚连上只能测出一小部分节点），
        // 又会周期性占满连接，下载和游戏里就会突然变慢/卡顿。
        name: "AUTO",
        type: "select",
        proxies: names,
      },
      {
        name: "GAME",
        type: "select",
        proxies: ["AUTO", ...regionFirst(names, settings.regionNodes)],
      },
    ],
    rules: buildRules({ ...settings, mode }),
  };
  return config;
}

export function renderMihomoConfig(options) {
  return YAML.stringify(buildMihomoConfig(options), { lineWidth: 0 });
}
