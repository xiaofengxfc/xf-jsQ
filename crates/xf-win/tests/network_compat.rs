//! 网卡识别兼容性：对照 test/network.test.js 的纯逻辑断言 + 本机真实枚举。

use xf_win::network::{
    classify_adapter, classify_media, detect_network, is_tunnel_address, is_tunnel_interface,
    network_fingerprint, pick_adapter, AdapterInfo, NetworkInfo,
};
use xf_win::network_ffi::enumerate_adapters;

fn adapter(desc: &str, media: &str, metric: u32, up: bool) -> AdapterInfo {
    AdapterInfo {
        desc: desc.to_string(),
        kind: classify_adapter(media, media),
        metric,
        up,
        ipv4: Vec::new(),
    }
}

fn with_ip(mut item: AdapterInfo, ip: &str) -> AdapterInfo {
    item.ipv4.push(ip.to_string());
    item
}

#[test]
fn media_maps_to_network_kind() {
    assert_eq!(classify_media("Native 802.11"), "wifi");
    assert_eq!(classify_media("802.3"), "ethernet");
    // 蓝牙 PAN 的 MediaType 也是 802.3，必须先判蓝牙。
    assert_eq!(classify_media("BlueTooth"), "bluetooth");
    // 蜂窝网卡叫 "Wireless WAN"，含 wireless，必须排在通用 wireless 之前。
    assert_eq!(classify_media("Wireless WAN"), "cellular");
    assert_eq!(classify_media("Unspecified"), "");
    assert_eq!(classify_media(""), "");
}

#[test]
fn media_type_is_the_fallback() {
    // PhysicalMediaType 是 Unspecified 时才看 MediaType。
    assert_eq!(classify_adapter("Unspecified", "802.3"), "ethernet");
    assert_eq!(classify_adapter("Native 802.11", "Native 802.11"), "wifi");
    assert_eq!(classify_adapter("Unspecified", "Unspecified"), "");
    assert_eq!(classify_adapter("", ""), "");
}

#[test]
fn picking_skips_tunnels_and_follows_route_metric() {
    let adapters = vec![
        // 开着 TUN 时系统里会有这张低度量的虚拟网卡，不能让它冒充「有线网络」。
        adapter("Mihomo TUN", "Unspecified", 1, true),
        adapter("TAP-Windows Adapter V9", "802.3", 2, true),
        adapter("Realtek PCIe GbE Family Controller", "802.3", 25, true),
        adapter(
            "Realtek RTL8852BE WiFi 6 802.11ax PCIe Adapter",
            "Native 802.11",
            40,
            true,
        ),
        adapter(
            "Bluetooth Device (Personal Area Network)",
            "BlueTooth",
            99_999,
            false,
        ),
    ];
    let picked = pick_adapter(&adapters).expect("应挑到网卡");
    assert_eq!(picked.kind, "ethernet");
    assert!(picked.desc.contains("Realtek PCIe"));
}

#[test]
fn no_usable_adapter_means_none() {
    let wifi_only = vec![adapter(
        "Intel(R) Wi-Fi 6 AX201 160MHz",
        "Native 802.11",
        35,
        true,
    )];
    assert_eq!(
        pick_adapter(&wifi_only).map(|item| item.kind),
        Some("wifi".to_string())
    );
    assert!(pick_adapter(&[]).is_none());
    // 只有虚拟机网卡时不能把它当成用户的真实链路。
    let hyperv = vec![adapter(
        "Hyper-V Virtual Ethernet Adapter",
        "802.3",
        1,
        true,
    )];
    assert!(pick_adapter(&hyperv).is_none());
}

#[test]
fn tunnel_names_are_recognized_without_catching_real_ones() {
    for name in [
        "Meta",
        "Meta 2",
        "mihomo",
        "utun3",
        "tun0",
        "wireguard",
        "OpenVPN TAP",
    ] {
        assert!(is_tunnel_interface(name), "{name} 应该算隧道网卡");
    }
    for name in [
        "以太网",
        "WLAN",
        "Ethernet 2",
        "Wi-Fi",
        "Loopback Pseudo-Interface 1",
    ] {
        assert!(!is_tunnel_interface(name), "{name} 是真实网卡");
    }
}

#[test]
fn tunnel_addresses_are_recognized() {
    assert!(is_tunnel_address("198.18.0.1"));
    assert!(is_tunnel_address("198.19.4.2"));
    assert!(is_tunnel_address("169.254.10.20"));
    assert!(!is_tunnel_address("192.168.1.10"));
    assert!(!is_tunnel_address("10.0.0.5"));
}

#[test]
fn bringing_up_the_tun_adapter_is_not_a_network_change() {
    let physical = NetworkInfo {
        kind: "ethernet".to_string(),
        adapter: "Realtek PCIe GbE".to_string(),
    };
    let before = vec![
        with_ip(adapter("以太网", "802.3", 25, true), "192.168.1.10"),
        with_ip(
            adapter("Loopback Pseudo-Interface 1", "Loopback", 99_999, true),
            "127.0.0.1",
        ),
    ];
    let mut after = before.clone();
    // mihomo 建 TUN 后多出来的网卡：名字叫 Meta，地址落在 fake-ip 段。
    after.push(with_ip(
        adapter("Meta", "Unspecified", 1, true),
        "198.18.0.1",
    ));
    after.push(with_ip(
        adapter("以太网 2", "802.3", 5, true),
        "169.254.33.7",
    ));
    assert_eq!(
        network_fingerprint(Some(&physical), &before),
        network_fingerprint(Some(&physical), &after),
        "TUN 上线不能算换网，否则自愈会反复重建"
    );

    // 真换网（同一块网卡换了 IPv4）必须还能识别出来。
    let moved = vec![with_ip(
        adapter("以太网", "802.3", 25, true),
        "192.168.2.10",
    )];
    assert_ne!(
        network_fingerprint(Some(&physical), &before),
        network_fingerprint(Some(&physical), &moved)
    );
}

#[test]
fn live_enumeration_finds_a_real_adapter() {
    let adapters = enumerate_adapters();
    assert!(!adapters.is_empty(), "应至少枚举到回环等网卡");
    // 虚拟机（CI runner 的网卡全是 Hyper-V 虚拟网卡）里没有用户真实上网的那块网卡，
    // 识别不出类型正是产品该有的结果；把枚举到的内容打出来，不在这里判失败。
    let Some(network) = detect_network(&adapters) else {
        for adapter in &adapters {
            println!(
                "没有可用物理网卡：{} kind={:?} up={} metric={} ipv4={:?}",
                adapter.desc, adapter.kind, adapter.up, adapter.metric, adapter.ipv4
            );
        }
        return;
    };
    assert!(!network.kind.is_empty());
    // 识别出的网卡上应当有真实 IPv4。
    let fingerprint = network_fingerprint(Some(&network), &adapters);
    assert!(
        fingerprint.starts_with(&network.kind),
        "指纹应包含类型: {fingerprint}"
    );
}
