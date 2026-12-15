//! mihomo 内核配置生成。
//!
//! 连接目标只有一种：全局代理。除私网与离线探测域名外，全部流量走 GAME 分组；
//! 国内大流量（视频/下载/商店 CDN）恒直连，打开 `split_china` 时按完整国内清单分流。

use crate::protocols::{sanitize_proxy, ProxyNode};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::net::{Ipv4Addr, Ipv6Addr};

pub const DEFAULT_MIXED_PORT: u16 = 7890;
pub const DEFAULT_CONTROL_PORT: u16 = 9090;
pub const DEFAULT_DNS_PORT: u16 = 1053;
pub const DEFAULT_TUN_MTU: u32 = 9000;

const PRIVATE_RULES: [&str; 10] = [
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

const OFFLINE_RULES: [&str; 2] = [
    "DOMAIN-SUFFIX,msftconnecttest.com,DIRECT",
    "DOMAIN-SUFFIX,msftncsi.com,DIRECT",
];

/// 平台差异：桌面端自己建 TUN，Android 由 VpnService 交 fd 给内核。
///
/// 这些字段是两份配置**唯一**合法的不一致之处。规则表、DNS 模板、proxy-groups
/// 顺序必须共用同一份——否则又回到"两端各写一套、改一处漏一处"。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformOptions {
    /// Android 传 3（VpnService 的 fd），桌面端不设——内核自己建网卡。
    pub tun_file_descriptor: Option<i32>,
    /// 由系统接管路由时置 false，否则内核会去改路由表，和 VpnService 打架。
    pub auto_route: bool,
    /// Android 用 `hijack`；桌面端留空，走 `dns-hijack`。
    pub dns_mode: Option<String>,
    /// 覆盖 `find_process_mode`：Android 上内核看不到 Android 进程表，必须用 `off`。
    pub find_process_mode: Option<String>,
    /// 平台特有的直连规则，排在兜底之前。
    ///
    /// Android 用它给 Google Play 的国内缓存段（203.208.32.0/19）开直连：
    /// 那段流量走境外节点会 302 超时，下载卡在很低的速率。
    pub extra_direct_rules: Vec<String>,
    /// 数据目录里有可用的 `geoip.metadb`：`GEOIP,CN,DIRECT` 才能进规则表。
    pub geoip_available: bool,
    /// 数据目录里有可用的 `geosite.dat`：`GEOSITE,cn,DIRECT` 才能进规则表。
    pub geosite_available: bool,
}

impl Default for PlatformOptions {
    fn default() -> Self {
        Self {
            tun_file_descriptor: None,
            auto_route: true,
            dns_mode: None,
            find_process_mode: None,
            extra_direct_rules: Vec::new(),
            geoip_available: false,
            geosite_available: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigSettings {
    pub mixed_port: u16,
    pub control_port: u16,
    pub dns_port: u16,
    pub secret: String,
    pub log_level: String,
    pub find_process_mode: String,
    pub tun_stack: String,
    pub tun_mtu: u32,
    /// 要不要按国内清单分流（关掉时只直连视频/下载这类大流量）。
    pub split_china: bool,
    /// 严格全局：除私网、离线探测与自定义规则外，所有流量都走节点（连国内大流量也不直连）。
    pub strict_global: bool,
    /// 用户自定义规则（`类型,值,目标`），排在私网之后、国内直连清单之前。
    pub custom_rules: Vec<String>,
    /// 平台差异（TUN fd / auto-route / dns-mode）。桌面端用默认值。
    pub platform: PlatformOptions,
}

impl Default for ConfigSettings {
    fn default() -> Self {
        Self {
            mixed_port: DEFAULT_MIXED_PORT,
            control_port: DEFAULT_CONTROL_PORT,
            dns_port: DEFAULT_DNS_PORT,
            secret: String::new(),
            log_level: "info".to_string(),
            find_process_mode: "strict".to_string(),
            tun_stack: "mixed".to_string(),
            tun_mtu: DEFAULT_TUN_MTU,
            split_china: false,
            strict_global: false,
            custom_rules: Vec::new(),
            platform: PlatformOptions::default(),
        }
    }
}

impl ConfigSettings {
    /// 从持久化设置取默认值；端口走 `Settings` 的越界夹紧。
    pub fn from_settings(settings: &crate::settings::Settings) -> Self {
        Self {
            mixed_port: settings.mixed_port(),
            control_port: settings.control_port(),
            log_level: "info".to_string(),
            tun_stack: settings.tun_stack.clone(),
            tun_mtu: if settings.tun_mtu > 0 {
                settings.tun_mtu
            } else {
                DEFAULT_TUN_MTU
            },
            split_china: settings.split_china,
            strict_global: settings.strict_global,
            custom_rules: settings.custom_rules.clone(),
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TunnelMode {
    Tun,
    System,
}

impl TunnelMode {
    pub fn parse(value: &str) -> Self {
        if value.eq_ignore_ascii_case("tun") {
            TunnelMode::Tun
        } else {
            TunnelMode::System
        }
    }

    pub fn tun_enabled(self) -> bool {
        matches!(self, TunnelMode::Tun)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MihomoConfig {
    #[serde(rename = "mixed-port")]
    pub mixed_port: u16,
    #[serde(rename = "allow-lan")]
    pub allow_lan: bool,
    #[serde(rename = "bind-address")]
    pub bind_address: String,
    /// 内核自己的路由模式，恒为 rule（是否走 TUN 由 `tun.enable` 决定）。
    pub mode: String,
    #[serde(rename = "log-level")]
    pub log_level: String,
    #[serde(rename = "external-controller")]
    pub external_controller: String,
    pub secret: String,
    pub ipv6: bool,
    #[serde(rename = "unified-delay")]
    pub unified_delay: bool,
    #[serde(rename = "tcp-concurrent")]
    pub tcp_concurrent: bool,
    #[serde(rename = "find-process-mode")]
    pub find_process_mode: String,
    pub profile: ProfileStore,
    pub dns: DnsConfig,
    pub tun: TunConfig,
    pub sniffer: SnifferConfig,
    pub proxies: Vec<Value>,
    #[serde(rename = "proxy-groups")]
    pub proxy_groups: Vec<ProxyGroup>,
    pub rules: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileStore {
    #[serde(rename = "store-selected")]
    pub store_selected: bool,
    #[serde(rename = "store-fake-ip")]
    pub store_fake_ip: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DnsConfig {
    pub enable: bool,
    pub listen: String,
    pub ipv6: bool,
    #[serde(rename = "enhanced-mode")]
    pub enhanced_mode: String,
    #[serde(rename = "fake-ip-range")]
    pub fake_ip_range: String,
    #[serde(rename = "fake-ip-filter")]
    pub fake_ip_filter: Vec<String>,
    #[serde(rename = "default-nameserver")]
    pub default_nameserver: Vec<String>,
    #[serde(rename = "proxy-server-nameserver")]
    pub proxy_server_nameserver: Vec<String>,
    pub nameserver: Vec<String>,
    /// 国内域名走国内 DNS，其余走经代理解析的境外 DNS：既防污染，也不向国内 DNS 泄漏境外域名。
    #[serde(rename = "nameserver-policy")]
    pub nameserver_policy: BTreeMap<String, Vec<String>>,
}

/// TUN 下的域名还原：目标只给到 IP 时从 TLS SNI / HTTP Host / QUIC 里嗅出域名，
/// 让域名规则（以及后续的 GeoIP、GeoSite 判定）能正常命中。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnifferConfig {
    pub enable: bool,
    #[serde(rename = "force-dns-mapping")]
    pub force_dns_mapping: bool,
    #[serde(rename = "parse-pure-ip")]
    pub parse_pure_ip: bool,
    #[serde(rename = "override-destination")]
    pub override_destination: bool,
    pub sniff: BTreeMap<String, SniffRule>,
    #[serde(rename = "skip-domain")]
    pub skip_domain: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SniffRule {
    pub ports: Vec<String>,
    #[serde(rename = "override-destination")]
    pub override_destination: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TunConfig {
    pub enable: bool,
    pub stack: String,
    #[serde(rename = "auto-route")]
    pub auto_route: bool,
    #[serde(rename = "auto-detect-interface")]
    pub auto_detect_interface: bool,
    #[serde(rename = "strict-route")]
    pub strict_route: bool,
    #[serde(rename = "dns-hijack")]
    pub dns_hijack: Vec<String>,
    /// Android 用 `hijack`；桌面端为 None，序列化时整条省略。
    #[serde(rename = "dns-mode", skip_serializing_if = "Option::is_none")]
    pub dns_mode: Option<String>,
    /// VpnService 交给内核的 fd；桌面端为 None。
    #[serde(rename = "file-descriptor", skip_serializing_if = "Option::is_none")]
    pub file_descriptor: Option<i32>,
    pub mtu: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyGroup {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub proxies: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RejectedNode {
    pub name: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BuiltConfig {
    pub config: MihomoConfig,
    /// 被内核规则拒掉的节点：调用方据此写日志/提示，不必重复计算。
    pub rejected: Vec<RejectedNode>,
}

pub fn private_rules() -> Vec<String> {
    PRIVATE_RULES
        .iter()
        .map(|rule| (*rule).to_string())
        .collect()
}

pub fn offline_rules() -> Vec<String> {
    OFFLINE_RULES
        .iter()
        .map(|rule| (*rule).to_string())
        .collect()
}

/// 国内「大流量」直连：视频、下载与应用商店的资源 CDN。
///
/// 全局代理也直连这些。它们动辄几百 KB/s 到几 MB/s，绕一趟境外节点纯亏带宽——
/// 这正是"开着全局代理下载/更新特别慢"的原因；普通国内网站访问量小，
/// 在全局模式下仍走节点，不影响"整机都经节点"的语义。
///
/// 规则代理用下面的完整清单，它是本清单的超集。
pub const CN_BULK_DIRECT_RULES: &[&str] = &[
    // 视频
    "DOMAIN-SUFFIX,bilibili.com,DIRECT",
    "DOMAIN-SUFFIX,hdslb.com,DIRECT",
    "DOMAIN-SUFFIX,bilivideo.com,DIRECT",
    "DOMAIN-SUFFIX,iqiyi.com,DIRECT",
    "DOMAIN-SUFFIX,youku.com,DIRECT",
    "DOMAIN-SUFFIX,mgtv.com,DIRECT",
    "DOMAIN-SUFFIX,douyin.com,DIRECT",
    "DOMAIN-SUFFIX,douyinvod.com,DIRECT",
    "DOMAIN-SUFFIX,snssdk.com,DIRECT",
    "DOMAIN-SUFFIX,kuaishou.com,DIRECT",
    "DOMAIN-SUFFIX,xunlei.com,DIRECT",
    // 网盘与音乐
    "DOMAIN-SUFFIX,pan.baidu.com,DIRECT",
    "DOMAIN-SUFFIX,baidupcs.com,DIRECT",
    "DOMAIN-SUFFIX,music.163.com,DIRECT",
    "DOMAIN-SUFFIX,ximalaya.com,DIRECT",
];

/// 国内直连清单：规则代理（以及打开了「全局代理也直连国内」）按域名分流用。
///
/// 刻意不用 `GEOIP,CN,DIRECT` 打头：那条规则要求内核先拿到 GeoIP 数据库，
/// 缺库时内核会现场去下载并卡住启动。需要 IP 级兜底时，由平台侧在有数据库的
/// 前提下把 `GEOIP,CN,DIRECT` 追加到 `platform.extra_direct_rules`（排在域名之后）。
pub const CN_DIRECT_RULES: &[&str] = &[
    // 顶级域：*.cn 覆盖绝大部分国内站点与其 CDN。
    "DOMAIN-SUFFIX,cn,DIRECT",
    // 腾讯 / 微信 / 腾讯云 / 腾讯视频
    "DOMAIN-SUFFIX,qq.com,DIRECT",
    "DOMAIN-SUFFIX,tencent.com,DIRECT",
    "DOMAIN-SUFFIX,tencent-cloud.net,DIRECT",
    "DOMAIN-SUFFIX,myqcloud.com,DIRECT",
    "DOMAIN-SUFFIX,weixin.com,DIRECT",
    "DOMAIN-SUFFIX,gtimg.com,DIRECT",
    "DOMAIN-SUFFIX,weiyun.com,DIRECT",
    "DOMAIN-SUFFIX,tenpay.com,DIRECT",
    // 阿里系：淘宝、天猫、阿里云、支付宝、1688
    "DOMAIN-SUFFIX,taobao.com,DIRECT",
    "DOMAIN-SUFFIX,tmall.com,DIRECT",
    "DOMAIN-SUFFIX,alicdn.com,DIRECT",
    "DOMAIN-SUFFIX,aliyun.com,DIRECT",
    "DOMAIN-SUFFIX,aliyuncs.com,DIRECT",
    "DOMAIN-SUFFIX,alipay.com,DIRECT",
    "DOMAIN-SUFFIX,alipayobjects.com,DIRECT",
    "DOMAIN-SUFFIX,1688.com,DIRECT",
    // 百度系：搜索、静态资源、网盘、云存储
    "DOMAIN-SUFFIX,baidu.com,DIRECT",
    "DOMAIN-SUFFIX,bdstatic.com,DIRECT",
    "DOMAIN-SUFFIX,baidustatic.com,DIRECT",
    "DOMAIN-SUFFIX,baidupcs.com,DIRECT",
    "DOMAIN-SUFFIX,bcebos.com,DIRECT",
    // 电商 / 生活 / 出行
    "DOMAIN-SUFFIX,jd.com,DIRECT",
    "DOMAIN-SUFFIX,pinduoduo.com,DIRECT",
    "DOMAIN-SUFFIX,yangkeduo.com,DIRECT",
    "DOMAIN-SUFFIX,meituan.com,DIRECT",
    "DOMAIN-SUFFIX,meituan.net,DIRECT",
    "DOMAIN-SUFFIX,dianping.com,DIRECT",
    "DOMAIN-SUFFIX,ele.me,DIRECT",
    "DOMAIN-SUFFIX,ctrip.com,DIRECT",
    "DOMAIN-SUFFIX,qunar.com,DIRECT",
    // 内容 / 视频 / 音乐
    "DOMAIN-SUFFIX,bilibili.com,DIRECT",
    "DOMAIN-SUFFIX,hdslb.com,DIRECT",
    "DOMAIN-SUFFIX,bilivideo.com,DIRECT",
    "DOMAIN-SUFFIX,iqiyi.com,DIRECT",
    "DOMAIN-SUFFIX,youku.com,DIRECT",
    "DOMAIN-SUFFIX,mgtv.com,DIRECT",
    "DOMAIN-SUFFIX,douyin.com,DIRECT",
    "DOMAIN-SUFFIX,douyinvod.com,DIRECT",
    "DOMAIN-SUFFIX,snssdk.com,DIRECT",
    "DOMAIN-SUFFIX,toutiao.com,DIRECT",
    "DOMAIN-SUFFIX,ixigua.com,DIRECT",
    "DOMAIN-SUFFIX,bytedance.com,DIRECT",
    "DOMAIN-SUFFIX,kuaishou.com,DIRECT",
    "DOMAIN-SUFFIX,163.com,DIRECT",
    "DOMAIN-SUFFIX,126.net,DIRECT",
    "DOMAIN-SUFFIX,127.net,DIRECT",
    "DOMAIN-SUFFIX,kugou.com,DIRECT",
    "DOMAIN-SUFFIX,kuwo.cn,DIRECT",
    "DOMAIN-SUFFIX,music.163.com,DIRECT",
    "DOMAIN-SUFFIX,ximalaya.com,DIRECT",
    "DOMAIN-SUFFIX,xunlei.com,DIRECT",
    "DOMAIN-SUFFIX,pan.baidu.com,DIRECT",
    // 社交 / 社区 / 资讯
    "DOMAIN-SUFFIX,zhihu.com,DIRECT",
    "DOMAIN-SUFFIX,weibo.com,DIRECT",
    "DOMAIN-SUFFIX,sina.com.cn,DIRECT",
    "DOMAIN-SUFFIX,sinaimg.cn,DIRECT",
    "DOMAIN-SUFFIX,xiaohongshu.com,DIRECT",
    "DOMAIN-SUFFIX,xhscdn.com,DIRECT",
    "DOMAIN-SUFFIX,sohu.com,DIRECT",
    "DOMAIN-SUFFIX,ifeng.com,DIRECT",
    // 工具 / 云 / 开发
    "DOMAIN-SUFFIX,csdn.net,DIRECT",
    "DOMAIN-SUFFIX,gitee.com,DIRECT",
    "DOMAIN-SUFFIX,juejin.cn,DIRECT",
    "DOMAIN-SUFFIX,cnblogs.com,DIRECT",
    "DOMAIN-SUFFIX,wps.cn,DIRECT",
    "DOMAIN-SUFFIX,360.com,DIRECT",
    // 手机厂商与系统更新
    "DOMAIN-SUFFIX,mi.com,DIRECT",
    "DOMAIN-SUFFIX,xiaomi.com,DIRECT",
    "DOMAIN-SUFFIX,huawei.com,DIRECT",
    "DOMAIN-SUFFIX,vivo.com,DIRECT",
    "DOMAIN-SUFFIX,oppo.com,DIRECT",
    // 国内平台站点（域名本身在国内，直连更快）
    "DOMAIN-SUFFIX,netease.com,DIRECT",
    "DOMAIN-SUFFIX,mihoyo.com,DIRECT",
    "DOMAIN-SUFFIX,wanmei.com,DIRECT",
    "DOMAIN-SUFFIX,sdo.com,DIRECT",
    "DOMAIN-SUFFIX,4399.com,DIRECT",
    "DOMAIN-SUFFIX,hypergryph.com,DIRECT",
];

pub fn cn_direct_rules() -> Vec<String> {
    CN_DIRECT_RULES
        .iter()
        .map(|rule| (*rule).to_string())
        .collect()
}

pub fn cn_bulk_direct_rules() -> Vec<String> {
    CN_BULK_DIRECT_RULES
        .iter()
        .map(|rule| (*rule).to_string())
        .collect()
}

const DOMESTIC_DNS: &[&str] = &[
    "https://dns.alidns.com/dns-query",
    "https://doh.pub/dns-query",
];

/// 境外域名交给经代理组解析的境外 DoH：本地 DNS 不参与，结果也不受污染影响。
const FOREIGN_DNS: &[&str] = &[
    "https://1.1.1.1/dns-query#GAME",
    "https://8.8.8.8/dns-query#GAME",
];

const CUSTOM_RULE_TYPES: &[&str] = &[
    "DOMAIN",
    "DOMAIN-SUFFIX",
    "DOMAIN-KEYWORD",
    "DOMAIN-REGEX",
    "IP-CIDR",
    "IP-CIDR6",
    "PROCESS-NAME",
    "PROCESS-PATH-WILDCARD",
    "GEOSITE",
    "GEOIP",
];

/// 校验并规范一条用户自定义规则：`类型,值,目标`，目标只能是 DIRECT / GAME。
pub fn normalize_custom_rule(input: &str) -> Result<String, String> {
    let text = input.trim();
    if text.is_empty() {
        return Err("规则为空".to_string());
    }
    let parts: Vec<&str> = text.split(',').map(str::trim).collect();
    if parts.len() < 3 {
        return Err("格式应为 类型,值,目标（例如 DOMAIN-SUFFIX,example.com,DIRECT）".to_string());
    }
    let kind = parts[0].to_ascii_uppercase();
    if !CUSTOM_RULE_TYPES.contains(&kind.as_str()) {
        return Err(format!("不支持的类型 {kind}"));
    }
    let value = parts[1];
    if value.is_empty() {
        return Err("匹配值为空".to_string());
    }
    if matches!(kind.as_str(), "IP-CIDR" | "IP-CIDR6") && !valid_cidr(&kind, value) {
        return Err(format!("CIDR 不合法：{value}"));
    }
    let target = parts[2].to_ascii_uppercase();
    if target != "DIRECT" && target != "GAME" {
        return Err("目标只能是 DIRECT 或 GAME".to_string());
    }
    let mut out = format!("{kind},{value},{target}");
    for option in &parts[3..] {
        let allowed = matches!(kind.as_str(), "IP-CIDR" | "IP-CIDR6")
            && option.eq_ignore_ascii_case("no-resolve");
        if !allowed {
            return Err(format!("不支持的附加选项 {option}"));
        }
        out.push_str(",no-resolve");
    }
    Ok(out)
}

fn valid_cidr(kind: &str, value: &str) -> bool {
    let Some((address, prefix)) = value.split_once('/') else {
        return false;
    };
    let Ok(bits) = prefix.parse::<u8>() else {
        return false;
    };
    if kind == "IP-CIDR" {
        address.parse::<Ipv4Addr>().is_ok() && bits <= 32
    } else {
        address.parse::<Ipv6Addr>().is_ok() && bits <= 128
    }
}

/// 批量校验自定义规则：空行与 `#` 注释跳过，去重并保持用户顺序。
pub fn normalize_custom_rules(raw: &[String]) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for line in raw {
        let text = line.trim();
        if text.is_empty() || text.starts_with('#') {
            continue;
        }
        let rule = normalize_custom_rule(text)
            .map_err(|error| format!("自定义规则「{text}」: {error}"))?;
        if seen.insert(rule.clone()) {
            out.push(rule);
        }
    }
    Ok(out)
}

fn domestic_dns() -> Vec<String> {
    DOMESTIC_DNS
        .iter()
        .map(|item| (*item).to_string())
        .collect()
}

fn custom_rules_for(settings: &ConfigSettings) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for line in &settings.custom_rules {
        let text = line.trim();
        if text.is_empty() || text.starts_with('#') {
            continue;
        }
        let Ok(rule) = normalize_custom_rule(text) else {
            continue;
        };
        let kind = rule.split(',').next().unwrap_or("").to_ascii_uppercase();
        if kind == "GEOIP" && !settings.platform.geoip_available {
            continue;
        }
        if kind == "GEOSITE" && !settings.platform.geosite_available {
            continue;
        }
        if seen.insert(rule.clone()) {
            out.push(rule);
        }
    }
    out
}

/// 自定义规则会把「本应境外解析」的域名改判直连：给它们的域名补一条国内 DNS 策略，
/// 否则直连前还要先经节点解析一次，节点不通时连直连域名都打不开。
fn add_custom_dns_policy(policy: &mut BTreeMap<String, Vec<String>>, rules: &[String]) {
    for rule in rules {
        let parts: Vec<&str> = rule.split(',').collect();
        if parts.len() < 3 || !parts[2].eq_ignore_ascii_case("DIRECT") {
            continue;
        }
        match parts[0].to_ascii_uppercase().as_str() {
            "DOMAIN" => {
                policy.insert(parts[1].to_string(), domestic_dns());
            }
            "DOMAIN-SUFFIX" => {
                policy.insert(format!("+.{domain}", domain = parts[1]), domestic_dns());
            }
            _ => {}
        }
    }
}

fn nameserver_policy(settings: &ConfigSettings) -> BTreeMap<String, Vec<String>> {
    let mut policy: BTreeMap<String, Vec<String>> = BTreeMap::new();
    // 严格全局限定「所有流量走节点」：连国内域名的 DNS 也不交给国内解析器，
    // 否则境外流量走了节点、域名查询却仍然泄漏给了国内 DNS。
    if !settings.strict_global {
        if settings.platform.geosite_available {
            policy.insert("geosite:cn".to_string(), domestic_dns());
        }
        for rule in cn_direct_rules()
            .iter()
            .chain(cn_bulk_direct_rules().iter())
        {
            if let Some(domain) = rule
                .strip_prefix("DOMAIN-SUFFIX,")
                .and_then(|rest| rest.strip_suffix(",DIRECT"))
            {
                policy.insert(format!("+.{domain}"), domestic_dns());
            }
        }
    }
    // 系统联网探测始终直连，解析也必须留在本地，否则节点不通时它会误报断网。
    for rule in offline_rules().iter() {
        if let Some(domain) = rule
            .strip_prefix("DOMAIN-SUFFIX,")
            .and_then(|rest| rest.strip_suffix(",DIRECT"))
        {
            policy.insert(format!("+.{domain}"), domestic_dns());
        }
    }
    // 局域网名字交给系统解析器，不能让国内 DoH 去查 .lan/.local。
    for key in ["localhost", "+.lan", "+.local"] {
        policy.insert(key.to_string(), vec!["system".to_string()]);
    }
    let custom = custom_rules_for(settings);
    add_custom_dns_policy(&mut policy, &custom);
    policy
}

pub fn build_dns(tun_enabled: bool, settings: &ConfigSettings) -> DnsConfig {
    DnsConfig {
        enable: true,
        // DNS 端口可被上一轮残留的内核占用，所以允许指定；0.0.0.0 只在 TUN 时需要。
        listen: if tun_enabled {
            format!("0.0.0.0:{}", settings.dns_port)
        } else {
            format!("127.0.0.1:{}", settings.dns_port)
        },
        ipv6: false,
        enhanced_mode: if tun_enabled { "fake-ip" } else { "redir-host" }.to_string(),
        fake_ip_range: "198.18.0.1/16".to_string(),
        fake_ip_filter: [
            "*.lan",
            "*.local",
            "+.msftconnecttest.com",
            "+.msftncsi.com",
            "localhost.ptlogin2.qq.com",
            "+.stun.*.*",
            "+.stun.*.*.*",
            "+.ntp.org",
            "time.*.com",
            "time.*.gov",
            "time.*.edu.cn",
            "time.*.apple.com",
            "+.push.apple.com",
            "connectivitycheck.gstatic.com",
            "captive.apple.com",
        ]
        .iter()
        .map(|item| (*item).to_string())
        .collect(),
        default_nameserver: vec!["223.5.5.5".to_string(), "119.29.29.29".to_string()],
        proxy_server_nameserver: vec!["223.5.5.5".to_string(), "119.29.29.29".to_string()],
        nameserver: FOREIGN_DNS.iter().map(|item| (*item).to_string()).collect(),
        nameserver_policy: nameserver_policy(settings),
    }
}

/// 嗅探只还原域名、不改写目标地址：改写会把直连目标也当成代理域名去解析。
pub fn build_sniffer() -> SnifferConfig {
    let mut sniff = BTreeMap::new();
    let rule = |ports: &[&str], override_destination: bool| SniffRule {
        ports: ports.iter().map(|item| (*item).to_string()).collect(),
        override_destination,
    };
    sniff.insert("HTTP".to_string(), rule(&["80", "8080-8880"], true));
    sniff.insert("TLS".to_string(), rule(&["443", "8443"], false));
    sniff.insert("QUIC".to_string(), rule(&["443", "8443"], false));
    SnifferConfig {
        enable: true,
        force_dns_mapping: true,
        parse_pure_ip: true,
        override_destination: false,
        sniff,
        skip_domain: vec!["Mijia Cloud".to_string(), "+.push.apple.com".to_string()],
    }
}

pub fn build_rules(settings: &ConfigSettings) -> Vec<String> {
    let mut rules = Vec::new();
    // 私网与探测域名先判定：局域网访问与系统联网探测不该被卷进代理。
    rules.extend(private_rules());
    rules.extend(offline_rules());
    // 用户自定义规则排在私网之后、国内直连之前：既能给国内域名开代理出口，
    // 也能把境外域名改成直连，不会被后面的国内直连清单盖掉。
    // 单行写错的规则只跳过它自己，不连累整份配置。
    rules.extend(custom_rules_for(settings));
    // 国内大流量（视频/下载/商店 CDN）默认直连：绕境外纯属把节点带宽和用户时间
    // 一起浪费掉。规则代理 / 打开 split_china 时用完整清单（大流量清单是它的子集）；
    // 严格全局则连这些也不直连，只保留平台必需项。
    if !settings.strict_global {
        if settings.split_china {
            rules.extend(cn_direct_rules());
            if settings.platform.geosite_available {
                rules.push("GEOSITE,cn,DIRECT".to_string());
            }
            if settings.platform.geoip_available {
                rules.push("GEOIP,CN,DIRECT".to_string());
            }
        } else {
            rules.extend(cn_bulk_direct_rules());
        }
    }
    rules.extend(settings.platform.extra_direct_rules.iter().cloned());
    rules.push("MATCH,GAME".to_string());
    rules
}

pub fn build_config(
    nodes: &[ProxyNode],
    tunnel: TunnelMode,
    settings: &ConfigSettings,
) -> Result<BuiltConfig, String> {
    if nodes.is_empty() {
        return Err("没有可用节点，无法生成配置".to_string());
    }
    // 兜底清洗：老缓存里可能留着内核不认的代理，混进去会让整份配置校验失败。
    let mut proxies = Vec::new();
    let mut usable_names = Vec::new();
    let mut rejected = Vec::new();
    // 节点名必须全局唯一，且不能叫 AUTO / GAME：
    // 重名会让内核拒绝整份配置；与分组同名则会构成自引用环，同样整份配置非法。
    // 两个订阅里出现同名节点（"香港 01"）在机场之间很常见，所以在这里统一改名。
    let mut used: std::collections::BTreeSet<String> = ["AUTO".to_string(), "GAME".to_string()]
        .into_iter()
        .collect();
    for node in nodes {
        match sanitize_proxy(&node.proxy) {
            Ok(mut clean) => {
                let base = match node.name.trim() {
                    "" => "未命名节点".to_string(),
                    value => value.to_string(),
                };
                let mut name = base.clone();
                let mut suffix = 1;
                while used.contains(&name) {
                    suffix += 1;
                    name = format!("{base} #{suffix}");
                }
                used.insert(name.clone());
                // 分组按名字引用节点，改名必须同步写回 proxy。
                clean.insert("name".to_string(), Value::String(name.clone()));
                usable_names.push(name);
                proxies.push(Value::Object(clean));
            }
            Err(message) => rejected.push(RejectedNode {
                name: node.name.clone(),
                message,
            }),
        }
    }
    if proxies.is_empty() {
        let detail = rejected
            .iter()
            .map(|item| format!("{}({})", item.name, item.message))
            .collect::<Vec<_>>()
            .join("；");
        return Err(format!("没有可用节点，全部被内核拒绝:{detail}"));
    }

    let tun_enabled = tunnel.tun_enabled();
    // AUTO 只是"没有手动选节点"时的兜底分组，由应用侧测速决定选谁。
    // 这里坚决不能用 url-test：内核会对全部节点做健康检查，既和应用的测速互相打架，
    // 又会周期性占满连接。
    let auto_group = ProxyGroup {
        name: "AUTO".to_string(),
        kind: "select".to_string(),
        proxies: usable_names.clone(),
    };
    let mut route_proxies = vec!["AUTO".to_string()];
    route_proxies.extend(usable_names.clone());
    // 组名沿用 GAME：它已是配置格式的一部分（内核切换与两端都按这个名字选组）。
    let route_group = ProxyGroup {
        name: "GAME".to_string(),
        kind: "select".to_string(),
        proxies: route_proxies,
    };

    let config = MihomoConfig {
        mixed_port: settings.mixed_port,
        allow_lan: false,
        bind_address: "127.0.0.1".to_string(),
        mode: "rule".to_string(),
        log_level: settings.log_level.clone(),
        external_controller: format!("127.0.0.1:{}", settings.control_port),
        secret: settings.secret.clone(),
        ipv6: false,
        unified_delay: true,
        tcp_concurrent: true,
        find_process_mode: settings
            .platform
            .find_process_mode
            .clone()
            .unwrap_or_else(|| settings.find_process_mode.clone()),
        profile: ProfileStore {
            store_selected: true,
            store_fake_ip: true,
        },
        dns: build_dns(tun_enabled, settings),
        tun: TunConfig {
            enable: tun_enabled,
            stack: settings.tun_stack.clone(),
            auto_route: settings.platform.auto_route,
            auto_detect_interface: true,
            strict_route: false,
            dns_hijack: vec!["any:53".to_string()],
            dns_mode: settings.platform.dns_mode.clone(),
            file_descriptor: settings.platform.tun_file_descriptor,
            // 和 mihomo 的默认值一致：比 1500 更不容易让隧道里的大包二次分片。
            mtu: settings.tun_mtu,
        },
        sniffer: build_sniffer(),
        proxies,
        proxy_groups: vec![auto_group, route_group],
        rules: build_rules(settings),
    };
    Ok(BuiltConfig { config, rejected })
}

pub fn render_yaml(config: &MihomoConfig) -> Result<String, String> {
    serde_yaml::to_string(config).map_err(|error| format!("配置序列化失败: {error}"))
}

/// 这条规则是不是依赖 GeoIP / GeoSite 数据库。
pub fn is_geo_rule(rule: &str) -> bool {
    let upper = rule.trim().to_ascii_uppercase();
    upper.starts_with("GEOIP,") || upper.starts_with("GEOSITE,")
}

/// 拿不到数据库时把 GEOIP / GEOSITE 规则摘掉。
///
/// 只有"国内直连分流"这几条依赖它，其余规则照常生效——以前这里是直接抛错，
/// 于是下载失败就整个连不上，用户看到的是"测速和加速都不能用"。
pub fn drop_geo_rules(rules: &[String]) -> (Vec<String>, usize) {
    let kept: Vec<String> = rules
        .iter()
        .filter(|rule| !is_geo_rule(rule))
        .cloned()
        .collect();
    let dropped = rules.len() - kept.len();
    (kept, dropped)
}

/// 离线近似判定一个域名/IP 会命中哪条规则（界面上的「规则测试」用）。
///
/// 只做域名、IP 与 MATCH 这类可以离线算的规则；GeoSite/GeoIP 需要数据库、
/// 进程规则需要进程信息，遇到时明确说明"交给内核按数据库判定"，不假装知道结果。
pub fn explain_rule(rules: &[String], input: &str) -> String {
    let target = input.trim().trim_end_matches('.').to_ascii_lowercase();
    if target.is_empty() {
        return "请输入域名或 IP".to_string();
    }
    let ip: Option<std::net::IpAddr> = target.parse().ok();
    let mut pending = Vec::new();
    for rule in rules {
        let parts: Vec<&str> = rule.split(',').map(str::trim).collect();
        if parts.len() < 2 {
            continue;
        }
        let kind = parts[0].to_ascii_uppercase();
        let matched = match kind.as_str() {
            "DOMAIN" => parts
                .get(1)
                .map(|value| target == value.to_ascii_lowercase())
                .unwrap_or(false),
            "DOMAIN-SUFFIX" => parts
                .get(1)
                .map(|value| {
                    let suffix = value.to_ascii_lowercase();
                    target == suffix || target.ends_with(&format!(".{suffix}"))
                })
                .unwrap_or(false),
            "DOMAIN-KEYWORD" => parts
                .get(1)
                .map(|value| target.contains(&value.to_ascii_lowercase()))
                .unwrap_or(false),
            "IP-CIDR" | "IP-CIDR6" => match (ip, parts.get(1)) {
                (Some(ip), Some(cidr)) => cidr_contains(&kind, cidr, ip),
                _ => false,
            },
            "MATCH" => true,
            "GEOSITE"
            | "GEOIP"
            | "DOMAIN-REGEX"
            | "PROCESS-NAME"
            | "PROCESS-PATH-WILDCARD"
            | "RULE-SET" => {
                pending.push(rule.clone());
                false
            }
            _ => false,
        };
        if matched {
            let target_name = if kind == "MATCH" {
                parts.get(1)
            } else {
                parts.get(2)
            };
            let target_name = target_name.copied().unwrap_or("未知");
            let action = if target_name == "DIRECT" {
                "直连"
            } else {
                "走节点"
            };
            if pending.is_empty() {
                return format!("命中 {rule} → {action}（{target_name}）");
            }
            let before = if kind == "MATCH" {
                "域名/规则清单未命中，".to_string()
            } else {
                String::new()
            };
            let note = pending.join("、");
            return format!("{before}命中 {rule} → {action}（{target_name}）。未判定需内核数据库的规则：{note}（若命中会提前返回）");
        }
    }
    "没有命中任何规则".to_string()
}

fn cidr_contains(kind: &str, cidr: &str, ip: std::net::IpAddr) -> bool {
    let Some((base, prefix)) = cidr.split_once('/') else {
        return false;
    };
    let Ok(bits) = prefix.parse::<u32>() else {
        return false;
    };
    match (kind, ip) {
        ("IP-CIDR", std::net::IpAddr::V4(ip)) => {
            let Ok(base) = base.parse::<Ipv4Addr>() else {
                return false;
            };
            let bits = bits.min(32);
            let mask = if bits == 0 {
                0
            } else {
                u32::MAX << (32 - bits)
            };
            (u32::from(ip) & mask) == (u32::from(base) & mask)
        }
        ("IP-CIDR6", std::net::IpAddr::V6(ip)) => {
            let Ok(base) = base.parse::<Ipv6Addr>() else {
                return false;
            };
            let bits = bits.min(128);
            let mask = if bits == 0 {
                0
            } else {
                u128::MAX << (128 - bits)
            };
            (u128::from(ip) & mask) == (u128::from(base) & mask)
        }
        _ => false,
    }
}
