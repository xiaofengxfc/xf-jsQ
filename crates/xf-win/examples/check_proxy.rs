//! 系统代理写入-还原验证：备份 → 写入 → 读回 → 还原 → 比对。
//!
//! 用法：check_proxy <data_dir>
//! 结束后会把系统代理恢复成原样；任何一步失败都依赖备份兜底。

fn main() {
    let data_dir = std::env::args()
        .nth(1)
        .expect("用法: check_proxy <data_dir>");
    let data_dir = std::path::PathBuf::from(data_dir);

    let before = xf_win::proxy::read();
    println!(
        "before: enabled={} server={:?} bypass_len={}",
        before.enabled,
        before.server,
        before.bypass.len()
    );

    let backup_path = xf_win::proxy::backup(&data_dir).expect("备份失败");
    println!("backup: {}", backup_path.display());

    let applied =
        xf_win::proxy::apply("127.0.0.1:7890", xf_win::proxy::DEFAULT_BYPASS).expect("写入失败");
    println!(
        "applied: enabled={} server={:?} bypass_len={}",
        applied.enabled,
        applied.server,
        applied.bypass.len()
    );
    assert!(applied.enabled, "写入后应处于启用状态");
    assert_eq!(applied.server, "127.0.0.1:7890");

    let restored = xf_win::proxy::restore(&data_dir).expect("还原失败");
    let after = xf_win::proxy::read();
    println!(
        "after: enabled={} server={:?} bypass_len={}",
        after.enabled,
        after.server,
        after.bypass.len()
    );
    if let Some(state) = restored {
        println!(
            "restore_returned: enabled={} server={:?}",
            state.enabled, state.server
        );
    }

    if before == after {
        println!("RESTORED_EXACTLY=true");
    } else {
        println!("RESTORED_EXACTLY=false");
        println!("  before={before:?}");
        println!("  after={after:?}");
        std::process::exit(1);
    }
}
