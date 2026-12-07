//! 端口占用检测与自动换端口。
//!
//! 旧版每次起一次 PowerShell 跑 `Get-NetTCPConnection -State Listen` 数条数，一次几百毫秒。
//! 这里直接试着绑定同一个地址：绑不上就是被占了。这比查表更贴近真正要回答的问题——
//! "内核还能不能用这个端口"。

use std::net::TcpListener;

/// 本机回环端口是否可用（代理端口、控制端口都绑在 127.0.0.1）。
pub fn is_port_free(port: u16) -> bool {
    TcpListener::bind(("127.0.0.1", port)).is_ok()
}

/// 全接口端口是否可用（DNS 端口在 TUN 模式下绑 0.0.0.0）。
pub fn is_port_free_any(port: u16) -> bool {
    TcpListener::bind(("0.0.0.0", port)).is_ok()
}

pub fn busy_ports(ports: &[u16]) -> Vec<u16> {
    ports
        .iter()
        .copied()
        .filter(|port| *port != 0 && !is_port_free(*port))
        .collect()
}

/// 按候选顺序取第一个可用端口；全被占用时返回最后一个候选（由上层报错）。
pub fn pick_free_port(candidates: &[u16]) -> u16 {
    if candidates.is_empty() {
        return 0;
    }
    for port in candidates {
        if *port != 0 && is_port_free(*port) {
            return *port;
        }
    }
    *candidates.last().unwrap_or(&0)
}
