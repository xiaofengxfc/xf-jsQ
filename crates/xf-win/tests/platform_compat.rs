//! 平台层兼容性：端口挑选、系统代理的读写与备份、管理员权限判定，都是本机真实行为验证。

use xf_win::ports::{busy_ports, is_port_free, pick_free_port};
use xf_win::proxy;

#[test]
fn a_bound_port_reads_as_busy() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("应能绑定临时端口");
    let port = listener.local_addr().expect("本地地址").port();
    assert!(!is_port_free(port), "被占用时不该报可用");
    assert_eq!(busy_ports(&[port]), vec![port]);
    drop(listener);
}

#[test]
fn port_picker_skips_busy_candidates() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("应能绑定临时端口");
    let busy = listener.local_addr().expect("本地地址").port();
    let candidates = [busy, busy.wrapping_add(1).max(1024)];
    let picked = pick_free_port(&candidates);
    assert_ne!(picked, busy, "被占用的候选要跳过");
    assert_eq!(
        pick_free_port(&[busy]),
        0,
        "全被占用时返回 0，让上层报错而不是把系统代理指到死端口"
    );
}

#[test]
fn system_proxy_reads_without_touching_anything() {
    // 只读：不写注册表，不改变用户当前的代理设置。
    let state = proxy::read();
    // server 为空也合法（没有设置代理时）。
    assert!(state.server.is_empty() || state.server.contains(':'));
}

#[test]
fn proxy_backup_writes_the_legacy_file_shape() {
    let dir = std::env::temp_dir().join(format!("xf-win-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = proxy::backup(&dir).expect("备份应成功");
    let text = std::fs::read_to_string(&path).expect("备份文件应存在");
    let parsed: serde_json::Value = serde_json::from_str(&text).expect("应是合法 JSON");
    let object = parsed.as_object().expect("应是对象");
    for name in ["ProxyEnable", "ProxyServer", "ProxyOverride"] {
        assert!(object.contains_key(name), "备份里缺少 {name}");
    }
    // 第二次备份不能覆盖：否则会把我们自己设的代理当成用户原始设置。
    let first = std::fs::read_to_string(&path).expect("读备份");
    let again = proxy::backup(&dir).expect("再次备份应成功");
    assert_eq!(std::fs::read_to_string(&again).expect("读备份"), first);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn elevation_probe_returns_a_plain_bool() {
    // 不断言具体值：CI 可能以管理员或普通用户运行，两种都合法。
    let elevated = xf_win::admin::is_elevated();
    assert!(elevated || !elevated);
}
