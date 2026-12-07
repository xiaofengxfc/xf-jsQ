//! 迁移校验工具：从标准输入读节点名，输出 `区域代码<TAB>名称`。
//! 用来和旧版 nodeRegion 逐行对拍。

use std::io::{self, BufRead};

fn main() {
    let stdin = io::stdin();
    for line in stdin.lock().lines().map_while(Result::ok) {
        let name = line.trim_end();
        if name.is_empty() {
            continue;
        }
        println!("{}\t{}", xf_core::regions::node_region(name), name);
    }
}
