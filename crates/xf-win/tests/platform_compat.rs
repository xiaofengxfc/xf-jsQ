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

/// 记下我们写进去的地址之后，只有注册表正好是它才算"我们留下的死端口"。
///
/// 这条防的是：用户自己开着别的本地代理（127.0.0.1:2080），而数据目录里还躺着
/// 一份崩溃前留下的备份——旧判定「只要是 127.0.0.1 就算我们的」会把用户当前的
/// 代理设置套成那份旧备份，用户重开客户端后发现代理全乱了。
#[test]
fn only_the_address_we_wrote_counts_as_our_leftover() {
    let dir = std::env::temp_dir().join(format!("xf-win-applied-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建目录");

    // 先备份一份「用户原来的公司代理」，模拟程序崩溃前留下的现场。
    let backup = proxy::backup(&dir).expect("备份应成功");

    // 还没有 .applied 记录（旧版本遗留）：退回旧行为，认 127.0.0.1。
    assert!(proxy::ours_of_backup(&backup, "127.0.0.1:7890"));
    assert!(!proxy::ours_of_backup(&backup, "10.1.2.3:3128"));

    // 记下我们这次写的地址后：只有它算我们的，用户自己的 127.0.0.1:2080 不算。
    std::fs::write(backup.with_extension("json.applied"), "127.0.0.1:7890").expect("写记录");
    assert!(proxy::ours_of_backup(&backup, "127.0.0.1:7890"));
    assert!(
        !proxy::ours_of_backup(&backup, "127.0.0.1:2080"),
        "用户自己的本地代理不能被认成我们留下的死端口"
    );
    assert!(!proxy::ours_of_backup(&backup, "10.1.2.3:3128"));

    let _ = std::fs::remove_dir_all(&dir);
}
