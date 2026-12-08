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

/// 按候选顺序取第一个可用端口；全被占用时返回 0，由上层明确报「没有可用的本地端口」。
///
/// 以前全忙时返回最后一个候选：内核绑不上端口不会退出，只是在日志里报错，
/// 于是系统代理被指到一个没人监听的端口——用户看到"已连接，但所有网站打不开"。
pub fn pick_free_port(candidates: &[u16]) -> u16 {
    for port in candidates {
        if *port != 0 && is_port_free(*port) {
            return *port;
        }
    }
    0
}

/// UDP 端口是否可用。
///
/// DNS 监听是 UDP：占着它的可能是别的 Clash，也可能是上次异常退出留下的内核。
/// 只查 TCP 会漏掉这种占用，结果内核起来了、域名类节点却全部解析失败。
pub fn is_udp_port_free(port: u16) -> bool {
    is_dns_port_free(port)
}

/// DNS 端口是否真的可用。
///
/// 内核按模式绑 `127.0.0.1:<port>`（系统代理）或 `0.0.0.0:<port>`（TUN），并且
/// TCP/UDP 都监听。只探 `0.0.0.0` 的 UDP 会漏掉"别人占了 127.0.0.1 的 DNS"——
/// Windows 允许两者并存，于是检查说空闲、内核绑不上（core.log 里那串
/// `Start DNS server error: bind: Only one usage...` 就是这么来的）。
pub fn is_dns_port_free(port: u16) -> bool {
    if port == 0 {
        return false;
    }
    let udp_ok = |address: &str| UdpSocket::bind((address, port)).is_ok();
    let tcp_ok = |address: &str| TcpListener::bind((address, port)).is_ok();
    udp_ok("127.0.0.1") && udp_ok("0.0.0.0") && tcp_ok("127.0.0.1") && tcp_ok("0.0.0.0")
}

/// DNS 监听端口：优先用偏好值，被占就换一个；候选全忙时让系统分配。
pub fn pick_free_udp_port(candidates: &[u16]) -> u16 {
    for port in candidates {
        if is_dns_port_free(*port) {
            return *port;
        }
    }
    UdpSocket::bind(("127.0.0.1", 0))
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
