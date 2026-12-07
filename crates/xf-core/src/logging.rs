//! 日志落盘与轮转。
//!
//! 内核和应用日志都长得快（内核几小时能到几十 MB），必须轮转，否则用户磁盘被吃掉。
//! 策略和旧版一致：超过阈值就把当前文件改名成 `.1`，只保留一份历史——
//! 排查问题通常只需要"刚出问题那一段"，留太多份反而占地方。

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// 与旧版一致的上限。
pub const DEFAULT_MAX_BYTES: u64 = 8 * 1024 * 1024;

fn rotated_path(path: &Path) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|item| item.to_os_string())
        .unwrap_or_default();
    name.push(".1");
    path.with_file_name(name)
}

/// 追加一行；写之前如果会超过上限，先把现有文件转成 `.1`。
///
/// 只留一份历史是刻意的：轮转发生在写入前，所以 `.1` 里永远是"上一段"，
/// 当前文件里是"这一段"，两段合起来覆盖最近 2×上限的日志。
pub fn append_with_rotation(path: &Path, text: &str, max_bytes: u64) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    if let Ok(metadata) = fs::metadata(path) {
        if metadata.len() + text.len() as u64 > max_bytes {
            let backup = rotated_path(path);
            let _ = fs::remove_file(&backup);
            fs::rename(path, &backup)?;
        }
    }
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    file.write_all(text.as_bytes())
}

/// 追加一行（自动补换行）。写失败不向上抛：日志写不进去不该让业务失败。
pub fn log_line(path: &Path, line: &str, max_bytes: u64) {
    let _ = append_with_rotation(path, &(line.to_string() + "\n"), max_bytes);
}
