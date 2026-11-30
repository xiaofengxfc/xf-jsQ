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

// 国内常驻域名：直连更快，也不会因为走了代理而出现区域/风控问题。
const CHINA_DOMAINS = [
  "cn",
  "qq.com",
  "tencent.com",
  "weixin.qq.com",
  "bilibili.com",
  "163.com",
  "126.net",
  "taobao.com",
  "tmall.com",
  "jd.com",
  "baidu.com",
  "aliyun.com",
  "alicdn.com",
  "mi.com",
  "huawei.com",
  "douyin.com",
  "zhihu.com",
  "csdn.net",
];

function offlineRules() {
  return [
    "DOMAIN-SUFFIX,msftconnecttest.com,DIRECT",
    "DOMAIN-SUFFIX,msftncsi.com,DIRECT",
  ];
}

function chinaRules(settings) {
  const rules = [];
  for (const domain of CHINA_DOMAINS) rules.push("DOMAIN-SUFFIX," + domain + ",DIRECT");
  if (settings.splitChina !== false) rules.push("GEOIP,CN,DIRECT");
  return rules;
}

// 游戏进程白名单：选中游戏的 profile 进程优先，其次用户在设置里自定义的进程。
function profileProcesses(profile, settings) {
  const fromProfile = profile && Array.isArray(profile.processes) ? profile.processes : [];
  const fromSettings = Array.isArray(settings.gameProcesses) ? settings.gameProcesses : [];
  return [...new Set([...fromProfile, ...fromSettings].map((name) => String(name || "").trim()).filter(Boolean))];
}

function buildRules(settings) {
  const rules = [];
  const profile = settings.profile;

  // 全局代理页：只有"一个都不放过"的语义才会无条件 GAME。
  if (settings.globalProxy) {
    rules.push(...PRIVATE_RULES);
    rules.push("MATCH,GAME");
    return rules;
  }

  // TUN 模式接管了整机流量，如果不做国内分流，访问国内网站也会绕一圈代理，
  // 既慢又容易被风控，表现为"连上了但很多网站打不开"。
  const tunEnabled = settings.mode === "tun";

  if (tunEnabled) {
    // 私网与探测域名必须最早判定，否则会被后面的 MATCH 卷进代理。
    rules.push(...PRIVATE_RULES);
    rules.push(...offlineRules());
    for (const name of profileProcesses(profile, settings)) rules.push("PROCESS-NAME," + name + ",GAME");
    if (profile) {
      for (const domain of profile.domains || []) rules.push("DOMAIN-SUFFIX," + domain + ",GAME");
    }
    rules.push(...chinaRules(settings));
    rules.push("MATCH,GAME");
    return rules;
  }

  // 系统代理模式：只有主动读系统代理的程序（浏览器、商店、启动器）会进来，
  // 游戏客户端多数无视系统代理。所以这里必须对进来的流量整体加速，
  // 但国内域名与私网仍然直连，避免"开了加速反而打不开网页"。
  const systemProcesses = profileProcesses(profile, settings);
  for (const name of systemProcesses) rules.push("PROCESS-NAME," + name + ",GAME");
  if (profile) {
    for (const domain of profile.domains || []) rules.push("DOMAIN-SUFFIX," + domain + ",GAME");
  }
  rules.push(...PRIVATE_RULES);
  rules.push(...offlineRules());
  rules.push(...chinaRules(settings));
  rules.push("MATCH,GAME");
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
    "find-process-mode": settings.findProcessMode || "always",
    profile: { "store-selected": true, "store-fake-ip": true },
    dns: buildDns(settings, tunEnabled),
    tun: {
      enable: tunEnabled,
      stack: settings.tunStack || "mixed",
      "auto-route": true,
      "auto-detect-interface": true,
      "strict-route": false,
      "dns-hijack": ["any:53"],
      mtu: Number(settings.tunMtu) || 1500,
    },
    proxies: nodes.map((node) => node.proxy),
    "proxy-groups": [
      {
        // AUTO 只作为"没有手动选节点"时的兜底分组。lazy=true 让内核在自己的测速之外
        // 不再周期性轰炸全部节点：对 Hysteria2/TUIC 这类 UDP 协议，频繁并发探测会造成
        // 明显掉线和延迟抖动，游戏里就表现为卡顿、掉线。
        name: "AUTO",
        type: "url-test",
        url: testUrl,
        interval: Math.max(300, Number(settings.urlTestInterval) || 600),
        tolerance: Number(settings.tolerance) || 30,
        lazy: true,
        proxies: names,
      },
      {
        name: "GAME",
        type: "select",
        proxies: ["AUTO", ...names],
      },
    ],
    rules: buildRules({ ...settings, mode }),
  };
  return config;
}

export function renderMihomoConfig(options) {
  return YAML.stringify(buildMihomoConfig(options), { lineWidth: 0 });
}
