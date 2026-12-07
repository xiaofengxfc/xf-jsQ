//! 对拍工具：打印进程快照（`名称<TAB>路径`），并报告耗时。
//! 用来和旧版的 `Get-Process` 比较覆盖面与速度。

use std::time::Instant;

fn main() {
    let started = Instant::now();
    let items = xf_win::processes::snapshot();
    let elapsed = started.elapsed();
    for item in &items {
        println!("{}\t{}", item.name, item.path);
    }
    eprintln!(
        "processes={} with_path={} elapsed_ms={}",
        items.len(),
        items.iter().filter(|item| !item.path.is_empty()).count(),
        elapsed.as_millis()
    );
}
