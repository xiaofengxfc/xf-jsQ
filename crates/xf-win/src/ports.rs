//! 端口占用检测与自动换端口。
//!
//! 旧版每次起一次 PowerShell 跑 `Get-NetTCPConnection -State Listen` 数条数，一次几百毫秒。
//! 这里直接试着绑定同一个地址：绑不上就是被占了。这比查表更贴近真正要回答的问题——
//! "内核还能不能用这个端口"。

use std::net::{TcpListener, UdpSocket};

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

/// UDP 端口是否可用。
///
/// DNS 监听是 UDP：占着它的可能是别的 Clash，也可能是上次异常退出留下的内核。
/// 只查 TCP 会漏掉这种占用，结果内核起来了、域名类节点却全部解析失败。
pub fn is_udp_port_free(port: u16) -> bool {
    port != 0 && UdpSocket::bind(("0.0.0.0", port)).is_ok()
}

/// DNS 监听端口：优先用偏好值，被占就换一个；候选全忙时让系统分配。
pub fn pick_free_udp_port(candidates: &[u16]) -> u16 {
    for port in candidates {
        if is_udp_port_free(*port) {
            return *port;
        }
    }
    UdpSocket::bind(("0.0.0.0", 0))
        .and_then(|socket| socket.local_addr())
        .map(|address| address.port())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::{is_udp_port_free, pick_free_udp_port};

    /// 自己占住的端口必须被判成不可用——这正是"DNS 端口被别的 Clash 占着"的场景。
    #[test]
    fn a_bound_udp_port_is_not_free() {
        let socket = std::net::UdpSocket::bind(("0.0.0.0", 0)).expect("应能占一个随机端口");
        let port = socket.local_addr().expect("取本地地址").port();
        assert!(!is_udp_port_free(port), "占着的 UDP 端口不该判成空闲");
        let picked = pick_free_udp_port(&[port]);
        assert_ne!(picked, port, "被占时应换到别的端口");
        assert_ne!(picked, 0, "系统应能给一个空闲端口");
    }
}
