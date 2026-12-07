//! 临时校验工具：把真实 data 目录下的文件读进新模型，确认字段没有丢。

fn main() {
    let path = std::env::args()
        .nth(1)
        .expect("用法: check_settings <path/to/settings.json>");
    let text = std::fs::read_to_string(&path).expect("读不到文件");
    let settings = xf_core::settings::Settings::parse(&text);
    println!(
        "mode={} tun={} mixed={} control={} mtu={}",
        settings.mode,
        settings.tun_enabled(),
        settings.mixed_port(),
        settings.control_port(),
        settings.tun_mtu
    );
    println!("subscription={}", settings.subscription_url);
    println!("selectedNode={}", settings.selected_node);
    println!("gameRegions={:?}", settings.game_regions);
    println!(
        "splitChina={} samples={} tolerance={}",
        settings.split_china, settings.samples, settings.tolerance
    );
    println!("extra keys={:?}", settings.extra.keys().collect::<Vec<_>>());
    let round_trip = xf_core::settings::Settings::parse(&settings.to_json_pretty());
    println!("round_trip_equal={}", round_trip == settings);
}
