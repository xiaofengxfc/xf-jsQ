//! 日志轮转：对照旧版 test/log-rotate.test.js。

use std::path::PathBuf;
use xf_core::logging::append_with_rotation;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("xf-log-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn appends_without_rotating_under_the_limit() {
    let dir = temp_dir("append");
    let path = dir.join("app.log");
    append_with_rotation(&path, "first\n", 1024).unwrap();
    append_with_rotation(&path, "second\n", 1024).unwrap();
    let text = std::fs::read_to_string(&path).expect("应存在");
    assert_eq!(text, "first\nsecond\n");
    assert!(!dir.join("app.log.1").exists(), "没超限不该轮转");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rotates_when_the_next_write_would_exceed_the_limit() {
    let dir = temp_dir("rotate");
    let path = dir.join("app.log");
    // 每条 10 字节、上限 25：第一次 10、第二次 20、第三次会到 30 → 轮转。
    append_with_rotation(&path, "0123456789", 25).unwrap();
    append_with_rotation(&path, "0123456789", 25).unwrap();
    append_with_rotation(&path, "0123456789", 25).unwrap();

    let current = std::fs::read_to_string(&path).expect("当前日志应存在");
    let backup = std::fs::read_to_string(dir.join("app.log.1")).expect("应有一份历史");
    assert_eq!(current, "0123456789", "轮转后当前文件只留最新一条");
    assert_eq!(backup, "01234567890123456789", "历史文件保留上一段");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn only_one_history_file_is_kept() {
    let dir = temp_dir("single-history");
    let path = dir.join("app.log");
    for _ in 0..10 {
        append_with_rotation(&path, "0123456789", 15).unwrap();
    }
    let rotated: Vec<String> = std::fs::read_dir(&dir)
        .expect("目录应存在")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(rotated.len(), 2, "只该有当前文件和一份历史: {rotated:?}");
    assert!(rotated.contains(&"app.log".to_string()));
    assert!(rotated.contains(&"app.log.1".to_string()));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn creates_missing_parent_directories() {
    let dir = temp_dir("mkdir");
    let path = dir.join("nested").join("deep").join("app.log");
    append_with_rotation(&path, "hello\n", 1024).unwrap();
    assert!(path.exists());
    let _ = std::fs::remove_dir_all(&dir);
}
