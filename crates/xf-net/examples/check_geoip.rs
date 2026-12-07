//! 对拍工具：检查一份 geoip.metadb 是否可用。

fn main() {
    let path = std::env::args()
        .nth(1)
        .expect("用法: check_geoip <geoip.metadb>");
    let path = std::path::PathBuf::from(path);
    let metadata = std::fs::metadata(&path);
    match metadata {
        Ok(meta) => println!("size={} bytes", meta.len()),
        Err(error) => {
            println!("读不到文件: {error}");
            return;
        }
    }
    let started = std::time::Instant::now();
    let valid = xf_net::geoip::file_looks_valid(&path);
    println!("valid={valid} read_ms={}", started.elapsed().as_millis());
}
