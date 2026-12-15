//! GeoSite 数据库（`geosite.dat`）随安装包内置的复制与校验。
//!
//! 内核只在规则里出现 `GEOSITE,` 时才需要它，但缺了或坏了会尝试现场下载，
//! 国内网络下经常卡到启动超时。所以和 GeoIP 库一样：随包内置，启动时复制进
//! 数据目录；校验不过就只按本地域名清单分流。

use std::io::Read;
use std::path::Path;

pub const GEOSITE_FILE: &str = "geosite.dat";
pub const GEOSITE_MIN_BYTES: usize = 1_000_000;
/// 在文件头部找得到的域名样例：确认是 GeoSite 数据集而不是错误页或半截文件。
const DOMAIN_MARKER: &[u8] = b"google.com";
const MARKER_WINDOW: usize = 256 * 1024;

pub fn bytes_look_valid(bytes: &[u8]) -> bool {
    bytes.len() >= GEOSITE_MIN_BYTES
        && bytes
            .windows(DOMAIN_MARKER.len())
            .any(|window| window == DOMAIN_MARKER)
}

pub fn file_looks_valid(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    if (metadata.len() as usize) < GEOSITE_MIN_BYTES {
        return false;
    }
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut head = vec![0_u8; MARKER_WINDOW];
    let Ok(read) = file.read(&mut head) else {
        return false;
    };
    head[..read]
        .windows(DOMAIN_MARKER.len())
        .any(|window| window == DOMAIN_MARKER)
}

fn newer_than(candidate: &Path, current: &Path) -> bool {
    fn stamp(path: &Path) -> Option<std::time::SystemTime> {
        std::fs::metadata(path)
            .and_then(|meta| meta.modified())
            .ok()
    }
    match (stamp(candidate), stamp(current)) {
        (Some(candidate), Some(current)) => candidate > current,
        _ => false,
    }
}

/// 把随包内置的 `geosite.dat` 落到数据目录。返回是否真的写了文件。
pub fn install_bundled(bundled: &Path, data_dir: &Path) -> Result<bool, String> {
    if !file_looks_valid(bundled) {
        return Err(format!(
            "内置的 GeoSite 数据库不可用: {}",
            bundled.display()
        ));
    }
    let target = data_dir.join(GEOSITE_FILE);
    if file_looks_valid(&target) && !newer_than(bundled, &target) {
        return Ok(false);
    }
    std::fs::create_dir_all(data_dir).map_err(|error| format!("创建数据目录失败: {error}"))?;
    // 先写 `.part` 再改名：内核正读着旧库时直接覆盖会失败，写一半还会留下坏文件。
    let part = data_dir.join(format!("{GEOSITE_FILE}.part"));
    std::fs::copy(bundled, &part).map_err(|error| {
        let _ = std::fs::remove_file(&part);
        format!("复制内置 GeoSite 数据库失败: {error}")
    })?;
    if std::fs::rename(&part, &target).is_err() {
        let _ = std::fs::remove_file(&target);
        std::fs::rename(&part, &target).map_err(|error| {
            let _ = std::fs::remove_file(&part);
            format!("替换 GeoSite 数据库失败: {error}")
        })?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn payload(fill: usize) -> Vec<u8> {
        let mut data = vec![b'x'; fill];
        let at = 32;
        data[at..at + DOMAIN_MARKER.len()].copy_from_slice(DOMAIN_MARKER);
        data
    }

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("xf-geosite-{tag}-{}-{seq}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("建临时目录");
        dir
    }

    #[test]
    fn small_or_foreign_files_are_rejected() {
        assert!(!bytes_look_valid(b"<html>error</html>"));
        assert!(!bytes_look_valid(&payload(1024)));
        assert!(bytes_look_valid(&payload(GEOSITE_MIN_BYTES)));
    }

    #[test]
    fn install_copies_once_and_repairs_broken_copy() {
        let root = temp_dir("install");
        let bundled = root.join("bundled.dat");
        let data = root.join("data");
        std::fs::write(&bundled, payload(GEOSITE_MIN_BYTES)).expect("写内置库");
        assert!(install_bundled(&bundled, &data).expect("应复制"));
        assert!(file_looks_valid(&data.join(GEOSITE_FILE)));
        assert!(!data.join(format!("{GEOSITE_FILE}.part")).exists());
        assert!(!install_bundled(&bundled, &data).expect("应跳过"));

        std::fs::write(data.join(GEOSITE_FILE), b"half").expect("写残库");
        assert!(install_bundled(&bundled, &data).expect("应替换"));
        assert!(file_looks_valid(&data.join(GEOSITE_FILE)));
        let _ = std::fs::remove_dir_all(root);
    }
}
