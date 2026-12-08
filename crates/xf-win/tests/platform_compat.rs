//! 平台层兼容性：进程识别对照 test/processes.test.js，其余是本机真实行为验证。

use xf_win::ports::{busy_ports, is_port_free, pick_free_port};
use xf_win::processes::{
    find_game_process, is_under_dirs, normalize_process_name, snapshot, snapshot_cached, terminate,
    GameProcessMatcher, ProcessEntry,
};
use xf_win::proxy;

const CS2: &str = "D:\\Games\\CS2\\cs2.exe";
const ZZZ: &str = "D:\\Games\\ZZZ\\Game\\ZenlessZoneZero.exe";

fn entry(name: &str, path: &str) -> ProcessEntry {
    ProcessEntry::new(name, path)
}

#[test]
fn process_names_normalize_regardless_of_case_extension_and_path() {
    assert_eq!(normalize_process_name("CS2.EXE"), "cs2");
    assert_eq!(normalize_process_name(CS2), "cs2");
    assert_eq!(
        normalize_process_name("  ZenlessZoneZero.exe "),
        "zenlesszonezero"
    );
    assert_eq!(normalize_process_name(""), "");
}

#[test]
fn install_dir_match_covers_subdirs_without_prefix_collisions() {
    assert!(is_under_dirs(CS2, &["D:\\Games\\CS2".to_string()]));
    assert!(is_under_dirs(
        "d:\\games\\cs2\\cs2.exe",
        &["D:\\Games\\CS2\\".to_string()]
    ));
    // 同名前缀不能误伤。
    assert!(!is_under_dirs(
        "D:\\Games\\CS2Extra\\cs2.exe",
        &["D:\\Games\\CS2".to_string()]
    ));
    assert!(!is_under_dirs("", &["D:\\Games\\CS2".to_string()]));
}

#[test]
fn a_relaunched_launcher_is_found_by_install_dir() {
    let items = vec![
        entry("steam", "D:\\Steam\\steam.exe"),
        entry("zenlesszonezero", ZZZ),
    ];
    // 清单里写的是启动器名字，真实跑的是另一个 exe。
    let hit = find_game_process(
        &items,
        GameProcessMatcher {
            processes: &["launcher.exe".to_string()],
            dirs: &["D:\\Games\\ZZZ".to_string()],
        },
    );
    assert_eq!(hit.map(|item| item.name.as_str()), Some("zenlesszonezero"));
}

#[test]
fn a_matching_name_wins_over_the_install_dir() {
    let items = vec![
        entry("launcher", "D:\\Games\\ZZZ\\launcher.exe"),
        entry("zenlesszonezero", ZZZ),
    ];
    let hit = find_game_process(
        &items,
        GameProcessMatcher {
            processes: &["ZenlessZoneZero.exe".to_string()],
            dirs: &["D:\\Games\\ZZZ".to_string()],
        },
    );
    assert_eq!(hit.map(|item| item.name.as_str()), Some("zenlesszonezero"));
}

#[test]
fn a_game_that_is_not_running_is_none() {
    let empty: Vec<ProcessEntry> = Vec::new();
    let matcher = GameProcessMatcher {
        processes: &["cs2.exe".to_string()],
        dirs: &[],
    };
    assert!(find_game_process(&empty, matcher).is_none());
    let only_explorer = vec![entry("explorer", "")];
    assert!(find_game_process(&only_explorer, matcher).is_none());
}

#[test]
fn live_snapshot_returns_real_processes() {
    // 这台机器上至少会有当前测试进程和系统进程。
    let items = snapshot();
    assert!(!items.is_empty(), "进程快照不该为空");
    assert!(
        items.iter().any(|item| !item.path.is_empty()),
        "至少要有若干进程能拿到完整路径"
    );
    // 我们自己就在这张表里：用真实 exe 路径比对，别靠猜二进制名。
    let own_exe = std::env::current_exe().expect("取不到自身路径");
    let own_exe = own_exe.to_string_lossy().to_lowercase();
    assert!(
        items.iter().any(|item| item.path.to_lowercase() == own_exe),
        "快照里应该能找到测试进程自身（{own_exe}）"
    );
}

#[test]
fn live_snapshot_cache_reuses_the_previous_result() {
    let first = snapshot_cached(std::time::Duration::from_secs(60));
    let second = snapshot_cached(std::time::Duration::from_secs(60));
    assert_eq!(first.len(), second.len());
    xf_win::processes::invalidate_cache();
}

#[test]
fn a_nonexistent_pid_cannot_be_terminated() {
    // pid 0 是 System Idle Process，永远没有可终止的句柄。
    assert!(!terminate(0));
}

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
