//! 对拍工具：打印网卡枚举结果与当前网络判定。

fn main() {
    let adapters = xf_win::network_ffi::enumerate_adapters();
    for adapter in &adapters {
        println!(
            "{}\t{}\tup={}\tmetric={}\tipv4={}",
            adapter.desc,
            if adapter.kind.is_empty() {
                "-"
            } else {
                &adapter.kind
            },
            adapter.up,
            adapter.metric,
            adapter.ipv4.join(";")
        );
    }
    let network = xf_win::network::detect_network(&adapters);
    match &network {
        Some(info) => println!("DETECTED\t{}\t{}", info.kind, info.adapter),
        None => println!("DETECTED\t-\t-"),
    }
    println!(
        "FINGERPRINT\t{}",
        xf_win::network::network_fingerprint(network.as_ref(), &adapters)
    );
}
