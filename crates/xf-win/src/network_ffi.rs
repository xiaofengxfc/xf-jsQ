//! 网卡枚举：`GetAdaptersAddresses` + `GetIpForwardTable`。
//!
//! 一次拿到全部网卡的名称、介质类型、运行状态、IPv4 地址，再从 IPv4 路由表取
//! 默认路由的度量，用来判断哪张网卡是"当前真正在上网的那张"。

use crate::network::{classify_adapter, media_from_if_type, AdapterInfo};
use std::ffi::c_void;
use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, NO_ERROR};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetAdaptersAddresses, GetIpForwardTable, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
    GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH, MIB_IPFORWARDTABLE,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_UNSPEC, SOCKADDR_IN};

const IF_OPER_STATUS_UP: i32 = 1;
/// 没有默认路由的网卡排在最后。
const NO_ROUTE_METRIC: u32 = 99_999;

fn wide_to_string(pointer: *const u16) -> String {
    if pointer.is_null() {
        return String::new();
    }
    let mut length = 0_usize;
    unsafe {
        while *pointer.add(length) != 0 && length < 512 {
            length += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(pointer, length))
    }
}

fn sockaddr_ipv4(address: *const c_void) -> Option<String> {
    if address.is_null() {
        return None;
    }
    let socket = unsafe { &*(address as *const SOCKADDR_IN) };
    if socket.sin_family != AF_INET {
        return None;
    }
    // sin_addr 是网络字节序的 u32。
    let raw = unsafe { socket.sin_addr.S_un.S_addr };
    let octets = raw.to_ne_bytes();
    Some(format!(
        "{}.{}.{}.{}",
        octets[0], octets[1], octets[2], octets[3]
    ))
}

/// 默认路由（0.0.0.0/0）上的接口度量：接口下标 → 最小度量。
fn default_route_metrics() -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let mut size = 0_u32;
    unsafe {
        GetIpForwardTable(std::ptr::null_mut(), &mut size, 0);
    }
    if size == 0 {
        return out;
    }
    let mut buffer = vec![0_u8; size as usize];
    let result =
        unsafe { GetIpForwardTable(buffer.as_mut_ptr() as *mut MIB_IPFORWARDTABLE, &mut size, 0) };
    if result != NO_ERROR {
        return out;
    }
    let table = unsafe { &*(buffer.as_ptr() as *const MIB_IPFORWARDTABLE) };
    let rows =
        unsafe { std::slice::from_raw_parts(table.table.as_ptr(), table.dwNumEntries as usize) };
    for row in rows {
        // 只认默认路由；0.0.0.0/0 的目标地址为 0。
        if row.dwForwardDest != 0 {
            continue;
        }
        out.push((row.dwForwardIfIndex, row.dwForwardMetric1));
    }
    out
}

/// 枚举本机全部网卡。
pub fn enumerate_adapters() -> Vec<AdapterInfo> {
    let mut size = 16 * 1024_u32;
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut buffer: Vec<u8>;
    loop {
        buffer = vec![0_u8; size as usize];
        let result = unsafe {
            GetAdaptersAddresses(
                AF_UNSPEC as u32,
                flags,
                std::ptr::null_mut(),
                buffer.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH,
                &mut size,
            )
        };
        if result == ERROR_BUFFER_OVERFLOW {
            // size 已被 API 填成需要的大小，重来一次。
            continue;
        }
        if result != NO_ERROR {
            return Vec::new();
        }
        break;
    }

    let routes = default_route_metrics();
    let mut adapters = Vec::new();
    let mut current = buffer.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
    while !current.is_null() {
        let adapter = unsafe { &*current };
        let desc = wide_to_string(adapter.Description as *const u16);
        let if_index = unsafe { adapter.Anonymous1.Anonymous.IfIndex };
        // 蓝牙 PAN 的 IFTYPE 就是以太网（6），只能从描述里认出来；
        // 它必须排在 802.3 之前判定，否则会显示成"有线网络"。
        let kind = if desc.to_lowercase().contains("bluetooth") {
            "bluetooth".to_string()
        } else {
            classify_adapter(media_from_if_type(adapter.IfType), "")
        };
        let metric = routes
            .iter()
            .filter(|(index, _)| *index == if_index)
            .map(|(_, metric)| *metric)
            .min()
            .unwrap_or(NO_ROUTE_METRIC);
        let up = adapter.OperStatus == IF_OPER_STATUS_UP;

        let mut ipv4 = Vec::new();
        let mut unicast = adapter.FirstUnicastAddress;
        while !unicast.is_null() {
            let entry = unsafe { &*unicast };
            let sockaddr = entry.Address.lpSockaddr as *const c_void;
            if let Some(address) = sockaddr_ipv4(sockaddr) {
                // 回环地址不算真实链路。
                if !address.starts_with("127.") {
                    ipv4.push(address);
                }
            }
            unicast = entry.Next;
        }

        adapters.push(AdapterInfo {
            desc,
            kind,
            metric,
            up,
            ipv4,
        });
        current = adapter.Next;
    }
    adapters
}
