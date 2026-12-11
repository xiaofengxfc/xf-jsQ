//! mihomo 内核配置生成。
//!
//! 规则由"从哪个页面点的加速"决定，不再由设置项决定：
//! - 代理页 / 控制中心磁贴：`global_proxy`，除私网外全部走 GAME；
//! - 游戏页：只把该游戏的进程、目录与域名送进 GAME，其余一律 DIRECT。
//!
//! 以前游戏页也用 `MATCH,GAME` 收尾，等于非游戏流量一起被代理，
//! 用户看到的是"只选了一个游戏，整机都在加速"。

use crate::protocols::{sanitize_proxy, ProxyNode};
use serde::{Deserialize, Serialize};
use serde_json::Value;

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

/// 正在加速的游戏：进程名、安装目录、自有域名。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameProfile {
    pub id: String,
    pub name: String,
    pub processes: Vec<String>,
    pub dirs: Vec<String>,
    pub domains: Vec<String>,
}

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
    /// 是否支持按进程/目录分流。Android 不支持，只能整机走 GAME。
    pub per_process_rules: bool,
}

impl Default for PlatformOptions {
    fn default() -> Self {
        Self {
            tun_file_descriptor: None,
            auto_route: true,
            dns_mode: None,
            find_process_mode: None,
            extra_direct_rules: Vec::new(),
            per_process_rules: true,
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
    /// 全局代理要不要也按国内清单分流（规则代理恒分流，不看这一项）。
    pub split_china: bool,
    /// 由入口决定，不是用户设置项。
    pub global_proxy: bool,
    pub game_processes: Vec<String>,
    pub profile: Option<GameProfile>,
    /// 区内节点名，用于把 GAME 组里的本区线路排到前面。
    pub region_nodes: Vec<String>,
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
            global_proxy: false,
            game_processes: Vec::new(),
            profile: None,
            region_nodes: Vec::new(),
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
            game_processes: settings.game_processes.clone(),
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
    // Steam 下载节点（国内也有，直连比绕节点快得多）
    "DOMAIN-SUFFIX,steamcontent.com,DIRECT",
    "DOMAIN-SUFFIX,steamstatic.com,DIRECT",
    "DOMAIN-SUFFIX,steamcdn-a.akamaihd.net,DIRECT",
    "DOMAIN-SUFFIX,steampipe.akamaized.net,DIRECT",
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
    "DOMAIN-SUFFIX,baidupcs.com,DIRECT",
    // 下载与商店 CDN（与「大流量」清单同一批，规则代理用这份完整清单）
    "DOMAIN-SUFFIX,steamcontent.com,DIRECT",
    "DOMAIN-SUFFIX,steamstatic.com,DIRECT",
    "DOMAIN-SUFFIX,steamcdn-a.akamaihd.net,DIRECT",
    "DOMAIN-SUFFIX,steampipe.akamaized.net,DIRECT",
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
    // 游戏平台 / 国内发行商（更新走这些域名，游戏内流量另有节点）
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

pub fn build_dns(tun_enabled: bool, dns_port: u16) -> DnsConfig {
    DnsConfig {
        enable: true,
        // DNS 端口可被上一轮残留的内核占用，所以允许指定；0.0.0.0 只在 TUN 时需要。
        listen: if tun_enabled {
            format!("0.0.0.0:{dns_port}")
        } else {
            format!("127.0.0.1:{dns_port}")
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
        ]
        .iter()
        .map(|item| (*item).to_string())
        .collect(),
        default_nameserver: vec!["223.5.5.5".to_string(), "119.29.29.29".to_string()],
        proxy_server_nameserver: vec!["223.5.5.5".to_string(), "119.29.29.29".to_string()],
        nameserver: vec![
            "https://dns.alidns.com/dns-query".to_string(),
            "https://doh.pub/dns-query".to_string(),
        ],
    }
}

/// 组内顺序：本区服节点排在前面，其它节点留在后面。
///
/// 顺序不是装饰——按区服加速时，内核第一次选线路和用户手动翻列表都按这个顺序看，
/// 区服外的节点排在后面就不会被误当成同区线路（仍然可选，只是不主动选）。
pub fn region_first(names: &[String], region_names: &[String]) -> Vec<String> {
    let mut preferred: Vec<String> = Vec::new();
    for name in region_names {
        if names.iter().any(|item| item == name) && !preferred.contains(name) {
            preferred.push(name.clone());
        }
    }
    let mut out = preferred.clone();
    for name in names {
        if !preferred.contains(name) {
            out.push(name.clone());
        }
    }
    out
}

/// 按安装目录分流：启动器（Steam / WeGame / 启动器壳）最终拉起哪个 exe，
/// 进程名往往和清单里写的不一样，只靠 PROCESS-NAME 就漏掉，游戏流量掉回 DIRECT。
/// 这里给每个游戏目录生成一条通配规则，目录下的任何可执行文件都算这个游戏。
pub fn profile_path_rules(dirs: &[String]) -> Vec<String> {
    let mut normalized: Vec<String> = Vec::new();
    for item in dirs {
        // 先统一斜杠再去重：D:/Games/X 与 D:\Games\X\ 是同一个目录。
        let dir = item
            .trim()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_string();
        if dir.is_empty() || normalized.contains(&dir) {
            continue;
        }
        normalized.push(dir);
    }
    normalized
        .into_iter()
        .map(|dir| format!("PROCESS-PATH-WILDCARD,{dir}\\*,GAME"))
        .collect()
}

/// 游戏进程白名单：选中游戏的 profile 进程优先，其次用户在设置里自定义的进程。
fn profile_processes(profile: Option<&GameProfile>, settings: &ConfigSettings) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let from_profile = profile.map(|item| item.processes.as_slice()).unwrap_or(&[]);
    for name in from_profile
        .iter()
        .chain(settings.game_processes.iter())
        .map(|name| name.trim())
        // 含逗号的进程名会把规则拼成 `PROCESS-NAME,a,b,GAME`，内核解析成不存在的代理。
        .filter(|name| !name.is_empty() && !name.contains(','))
    {
        if !out.iter().any(|item| item == name) {
            out.push(name.to_string());
        }
    }
    out
}

pub fn build_rules(settings: &ConfigSettings) -> Vec<String> {
    let mut rules = Vec::new();
    if settings.global_proxy {
        rules.extend(private_rules());
        rules.extend(offline_rules());
        // 国内大流量（视频/下载/商店 CDN）一律直连，全局代理也一样：
        // 这些资源国内就有节点，绕境外纯属把节点带宽和用户时间一起浪费掉。
        // 打开 split_china 时用完整清单（本清单是它的子集），否则只直连这些大流量。
        if settings.split_china {
            rules.extend(cn_direct_rules());
        } else {
            rules.extend(cn_bulk_direct_rules());
        }
        rules.extend(settings.platform.extra_direct_rules.iter().cloned());
        rules.push("MATCH,GAME".to_string());
        return rules;
    }

    // 私网与探测域名先判定：游戏客户端做局域网联机时不该被卷进代理。
    rules.extend(private_rules());
    rules.extend(offline_rules());
    // 平台不支持按进程分流（Android）：整机走 GAME，和旧版手机端行为一致。
    if !settings.platform.per_process_rules {
        rules.extend(cn_bulk_direct_rules());
        rules.extend(settings.platform.extra_direct_rules.iter().cloned());
        rules.push("MATCH,GAME".to_string());
        return rules;
    }
    for name in profile_processes(settings.profile.as_ref(), settings) {
        rules.push(format!("PROCESS-NAME,{name},GAME"));
    }
    if let Some(profile) = settings.profile.as_ref() {
        rules.extend(profile_path_rules(&profile.dirs));
        for domain in &profile.domains {
            // 清单/用户输入里混进空域名或带逗号的脏值会拼出非法规则，内核直接拒整份配置。
            let domain = domain.trim().trim_start_matches('.');
            if domain.is_empty() || domain.contains(',') || domain.contains(char::is_whitespace) {
                continue;
            }
            rules.push(format!("DOMAIN-SUFFIX,{domain},GAME"));
        }
    }
    rules.extend(settings.platform.extra_direct_rules.iter().cloned());
    rules.push("MATCH,DIRECT".to_string());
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
    let mut game_proxies = vec!["AUTO".to_string()];
    game_proxies.extend(region_first(&usable_names, &settings.region_nodes));
    let game_group = ProxyGroup {
        name: "GAME".to_string(),
        kind: "select".to_string(),
        proxies: game_proxies,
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
        dns: build_dns(tun_enabled, settings.dns_port),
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
        proxies,
        proxy_groups: vec![auto_group, game_group],
        rules: build_rules(settings),
    };
    Ok(BuiltConfig { config, rejected })
}

pub fn render_yaml(config: &MihomoConfig) -> Result<String, String> {
    serde_yaml::to_string(config).map_err(|error| format!("配置序列化失败: {error}"))
}

/// 这条规则是不是依赖 GeoIP 数据库。
pub fn is_geo_rule(rule: &str) -> bool {
    rule.trim().to_ascii_uppercase().starts_with("GEOIP,")
}

/// 拿不到数据库时把 GEOIP 规则摘掉。
///
/// 只有"国内直连分流"这一条依赖它，其余规则照常生效——以前这里是直接抛错，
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
