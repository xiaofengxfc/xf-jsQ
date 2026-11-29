import YAML from "yaml";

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
  return {
    enable: true,
    listen: tunEnabled ? "0.0.0.0:1053" : "127.0.0.1:1053",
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

const STEAM_DOMAINS = [
  "steampowered.com",
  "steamcommunity.com",
  "steamstatic.com",
  "steamcontent.com",
  "steamserver.net",
  "steamusercontent.com",
  "steam-chat.com",
  "steamgames.com",
  "steamchina.com",
  "steambroadcast.akamaized.net",
];

function buildRules(settings) {
  const rules = [];
  if (settings.profile === "steam") {
    const processes = [...new Set(["steam.exe", "steamwebhelper.exe", "steamservice.exe", ...(Array.isArray(settings.gameProcesses) ? settings.gameProcesses : [])])];
    for (const name of processes) rules.push("PROCESS-NAME," + name + ",GAME");
    rules.push(...PRIVATE_RULES);
    for (const domain of STEAM_DOMAINS) rules.push("DOMAIN-SUFFIX," + domain + ",GAME");
    rules.push("MATCH,DIRECT");
    return rules;
  }
  const processes = Array.isArray(settings.gameProcesses) ? settings.gameProcesses : [];
  for (const name of processes) {
    const clean = String(name || "").trim();
    if (clean) rules.push("PROCESS-NAME," + clean + ",GAME");
  }
  rules.push(...PRIVATE_RULES);
  rules.push("DOMAIN-SUFFIX,msftconnecttest.com,DIRECT");
  rules.push("DOMAIN-SUFFIX,msftncsi.com,DIRECT");
  if (settings.splitChina !== false) rules.push("GEOIP,CN,DIRECT");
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
        name: "AUTO",
        type: "url-test",
        url: testUrl,
        interval: Number(settings.urlTestInterval) || 300,
        tolerance: Number(settings.tolerance) || 30,
        lazy: false,
        proxies: names,
      },
      {
        name: "GAME",
        type: "select",
        proxies: ["AUTO", ...names],
      },
    ],
    rules: buildRules(settings),
  };
  return config;
}

export function renderMihomoConfig(options) {
  return YAML.stringify(buildMihomoConfig(options), { lineWidth: 0 });
}
