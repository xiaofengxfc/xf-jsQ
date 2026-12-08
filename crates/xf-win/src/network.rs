//! 网络类型识别。
//!
//! 浏览器给不出「Wi-Fi / 有线 / 移动网络」的区别，所以由本机的物理网卡判断。
//! 旧版靠两次 PowerShell（`Get-NetRoute` + `Get-NetAdapter`），这里直调
//! `GetAdaptersAddresses` 拿网卡 + `GetIpForwardTable` 拿默认路由度量。
//!
//! 判定里有三处是踩过坑的：
//! - 蓝牙 PAN 的介质类型也是 802.3，必须先判蓝牙；
//! - 蜂窝网卡的介质叫 "Wireless WAN"，含 wireless，必须排在通用 wireless 之前；
//! - 开着 TUN 时系统里多一张低度量的虚拟网卡（名字叫 Meta），不排除就会把「有线」判错，
//!   而且它上线的那一刻会被误判成「换网」，自愈会反复重建连接。

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AdapterInfo {
    pub desc: String,
    /// 已归类好的网络类型：wifi / ethernet / cellular / bluetooth；识别不出为空。
    pub kind: String,
    /// 默认路由度量；没有默认路由的网卡是 99999。
    pub metric: u32,
    pub up: bool,
    /// 该网卡上的非回环 IPv4 地址。
    pub ipv4: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NetworkInfo {
    pub kind: String,
    pub adapter: String,
}

/// 隧道网卡：mihomo 的 TUN（默认叫 Meta）、TAP、WireGuard 之类都不算用户的真实链路。
pub fn is_tunnel_interface(name: &str) -> bool {
    let text = name.trim().to_lowercase();
    if text.is_empty() {
        return false;
    }
    // 精确匹配 "meta" / "meta 2"
    if let Some(rest) = text.strip_prefix("meta") {
        let rest = rest.trim();
        if rest.is_empty() || rest.chars().all(|character| character.is_ascii_digit()) {
            return true;
        }
    }
    for needle in ["mihomo", "clash", "wintun", "wireguard", "openvpn"] {
        if text.contains(needle) {
            return true;
        }
    }
    let tokens: Vec<&str> = text
        .split(|character: char| !character.is_ascii_alphanumeric())
        .filter(|token| !token.is_empty())
        .collect();
    tokens.iter().any(|token| {
        token.starts_with("utun") || token.starts_with("tun") || token.starts_with("tap")
    }) || tokens.contains(&"vpn")
}

/// 隧道/虚拟网卡自己的地址段：198.18.0.0/15 是 mihomo 的 fake-ip 段，
/// 169.254 是未连接的 APIPA。
pub fn is_tunnel_address(address: &str) -> bool {
    let text = address.trim();
    text.starts_with("198.18.") || text.starts_with("198.19.") || text.starts_with("169.254.")
}

/// 网卡全称里出现这些词的都不是用户的真实上网链路。
fn is_virtual_adapter(desc: &str) -> bool {
    let text = desc.to_lowercase();
    if text.is_empty() {
        return false;
    }
    for needle in [
        "virtual",
        "hyper-v",
        "vmware",
        "virtualbox",
        "loopback",
        "tap-",
        "tap adapter",
        "wintun",
        "mihomo",
        "tailscale",
        "zerotier",
        "wireguard",
        "openvpn",
        "wan miniport",
        "wi-fi direct",
        "microsoft wi-fi",
        "bluetooth device",
        "npcap",
        "tunnel",
    ] {
        if text.contains(needle) {
            return true;
        }
    }
    text.split(|character: char| !character.is_ascii_alphanumeric())
        .any(|token| token == "vpn")
}

/// 介质描述 → 网络类型。
///
/// 判定顺序有讲究：蓝牙 PAN 的 MediaType 也是 802.3，必须先判蓝牙；
/// 蜂窝网卡的介质叫 "Wireless WAN"，含 wireless，必须排在通用 wireless 之前。
pub fn classify_media(media: &str) -> String {
    let text = media.trim().to_lowercase();
    if text.is_empty() {
        return String::new();
    }
    if text.contains("bluetooth") {
        return "bluetooth".to_string();
    }
    if text.contains("802.11")
        || text.contains("wi-fi")
        || text.contains("wifi")
        || text.contains("wlan")
    {
        return "wifi".to_string();
    }
    if text.contains("wwan")
        || text.contains("wireless wan")
        || text.contains("mobile")
        || text.contains("broadband")
        || text.contains("cellular")
    {
        return "cellular".to_string();
    }
    if text.contains("802.3") || text.contains("ethernet") {
        return "ethernet".to_string();
    }
    if text.contains("wireless") {
        return "wifi".to_string();
    }
    String::new()
}

/// PhysicalMediaType 是 Unspecified 时才看 MediaType。
pub fn classify_adapter(media: &str, media_type: &str) -> String {
    let first = classify_media(media);
    if first.is_empty() {
        classify_media(media_type)
    } else {
        first
    }
}

/// Windows 的 IFTYPE 常量转成介质描述，复用上面那套判定。
///
/// 隧道（131）和回环（24）故意映射成 Unspecified：它们不是用户的上网链路，
/// 而且隧道网卡的默认路由度量往往最低，能被选中就会把"有线网络"判成隧道。
pub fn media_from_if_type(if_type: u32) -> &'static str {
    match if_type {
        6 => "802.3",
        71 => "Native 802.11",
        243 | 244 => "Wireless WAN",
        _ => "Unspecified",
    }
}

/// 挑当前在用的物理网卡：排除 TUN/TAP/虚拟机，再按默认路由度量排序。
pub fn pick_adapter(adapters: &[AdapterInfo]) -> Option<AdapterInfo> {
    let mut candidates: Vec<&AdapterInfo> = adapters
        .iter()
        .filter(|adapter| adapter.up)
        .filter(|adapter| !is_virtual_adapter(&adapter.desc))
        .filter(|adapter| !adapter.kind.is_empty())
        .collect();
    candidates.sort_by_key(|adapter| adapter.metric);
    candidates.first().map(|adapter| (*adapter).clone())
}

/// 网络指纹：类型 + 网卡 + 本机真实 IPv4。
///
/// 换 Wi-Fi / 拔网线 / 切热点时，即使网卡名没变，IPv4 也会变，
/// 用它来判断"网络换了，TUN 需要重建"。隧道网卡的地址必须排除：
/// TUN 一建立指纹就变，会被误判成"换网"，自愈反复重建最后放弃。
pub fn network_fingerprint(network: Option<&NetworkInfo>, adapters: &[AdapterInfo]) -> String {
    let kind = network.map(|item| item.kind.as_str()).unwrap_or("");
    let adapter = network.map(|item| item.adapter.as_str()).unwrap_or("");
    let mut addresses: Vec<String> = adapters
        .iter()
        // 和 `pick_adapter` 用同一套过滤：虚拟网卡（VMware/Hyper-V/Wi-Fi Direct/蓝牙 PAN）
        // 地址增删不代表换网，把它们算进指纹会白白触发重建，几次之后就连自愈额度都用光。
        .filter(|item| !is_tunnel_interface(&item.desc))
        .filter(|item| !is_virtual_adapter(&item.desc))
        .flat_map(|item| item.ipv4.iter().cloned())
        .filter(|address| !is_tunnel_address(address) && !address.starts_with("127."))
        .collect();
    addresses.sort();
    addresses.dedup();
    [kind, adapter, &addresses.join(",")]
        .iter()
        .filter(|part| !part.is_empty())
        .map(|part| (*part).to_string())
        .collect::<Vec<_>>()
        .join("|")
}

/// 网络类型 → 界面文案用的键（真正的文案在 xf-core::catalog）。
pub fn detect_network(adapters: &[AdapterInfo]) -> Option<NetworkInfo> {
    pick_adapter(adapters).map(|adapter| NetworkInfo {
        kind: adapter.kind,
        adapter: adapter.desc,
    })
}
