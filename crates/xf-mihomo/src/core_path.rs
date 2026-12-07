//! 内核可执行文件的定位。
//!
//! 兼容旧版的三个候选名：发布包里带的是 `mihomo.exe`，用户自己丢进来的可能是
//! `mihomo-windows-amd64-compatible.exe`，开发机上可能叫 `mihomo`。

use std::path::{Path, PathBuf};

/// 发布时附带的内核版本，下载兜底时按它拼 URL。
pub const CORE_VERSION: &str = "1.19.34";

const CANDIDATES: [&str; 3] = [
    "mihomo.exe",
    "mihomo",
    "mihomo-windows-amd64-compatible.exe",
];

pub const CORE_DIR_ENV: &str = "XF_CORE_DIR";

/// 内核目录：优先取 `XF_CORE_DIR`，否则用数据根目录下的 `core`。
pub fn core_dir(default_root: &Path) -> PathBuf {
    match std::env::var(CORE_DIR_ENV) {
        Ok(value) if !value.trim().is_empty() => PathBuf::from(value.trim()),
        _ => default_root.join("core"),
    }
}

/// 在目录里找内核可执行文件，按候选顺序取第一个存在的。
pub fn core_path(dir: &Path) -> Option<PathBuf> {
    CANDIDATES
        .iter()
        .map(|name| dir.join(name))
        .find(|candidate| candidate.is_file())
}
