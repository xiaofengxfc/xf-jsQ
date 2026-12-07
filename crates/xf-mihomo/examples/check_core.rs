//! 端到端联调：用真实的 mihomo 内核验证配置生成 + 进程管理 + API 客户端。
//!
//! 用法：check_core <settings.json> <nodes.json> <mihomo.exe>
//!
//! 会在临时目录里生成配置、拉起内核、查询接口、再把它停掉。
//! 端口全部选空闲端口，TUN 关闭——不会碰本机的网络设置。

use std::time::{Duration, Instant};
use xf_core::config::{build_config, render_yaml, ConfigSettings, TunnelMode};
use xf_core::protocols::proxy_from_clash;
use xf_core::settings::Settings;
use xf_mihomo::client::CoreClient;
use xf_mihomo::process::{config_path, reap_stale, CoreProcess};

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 3 {
        eprintln!("用法: check_core <settings.json> <nodes.json> <mihomo.exe>");
        std::process::exit(2);
    }
    let exe = std::path::PathBuf::from(&args[2]);
    if !exe.is_file() {
        eprintln!("找不到内核: {}", exe.display());
        std::process::exit(2);
    }

    let settings_text = std::fs::read_to_string(&args[0]).expect("读不到 settings.json");
    let nodes_text = std::fs::read_to_string(&args[1]).expect("读不到 nodes.json");
    let settings = Settings::parse(&settings_text);
    let document: serde_json::Value =
        serde_json::from_str(&nodes_text).expect("nodes.json 不是合法 JSON");
    let mut nodes = Vec::new();
    for subscription in document
        .get("subscriptions")
        .and_then(serde_json::Value::as_array)
        .cloned()
        .unwrap_or_default()
    {
        for entry in subscription
            .get("nodes")
            .and_then(serde_json::Value::as_array)
            .cloned()
            .unwrap_or_default()
        {
            if let Some(serde_json::Value::Object(proxy)) = entry.get("proxy").cloned() {
                nodes.push(proxy_from_clash(&proxy, nodes.len()));
            }
        }
    }

    // 全部选空闲端口，避免撞上用户正在跑的实例。
    let mixed_port = xf_win::ports::pick_free_port(&[27890, 27891, 27892, 27893]);
    let control_port = xf_win::ports::pick_free_port(&[29090, 29091, 29092, 29093]);
    let dns_port = xf_win::ports::pick_free_port(&[21053, 21054, 21055]);
    println!("ports: mixed={mixed_port} control={control_port} dns={dns_port}");

    let data_dir = std::env::temp_dir().join(format!("xf-mihomo-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data_dir);
    std::fs::create_dir_all(&data_dir).expect("建临时目录");

    let mut config_settings = ConfigSettings::from_settings(&settings);
    config_settings.mixed_port = mixed_port;
    config_settings.control_port = control_port;
    config_settings.dns_port = dns_port;
    config_settings.secret = "e2e-secret".to_string();
    let built = build_config(&nodes, TunnelMode::System, &config_settings).expect("生成配置");
    let yaml = render_yaml(&built.config).expect("序列化配置");
    let config = config_path(&data_dir);
    std::fs::write(&config, yaml).expect("写配置");
    println!(
        "config: proxies={} rules={} rejected={}",
        built.config.proxies.len(),
        built.config.rules.len(),
        built.rejected.len()
    );

    // 先清理同名可执行文件的残留实例，再拉起。
    let stale = reap_stale(&exe, None);
    if !stale.is_empty() {
        println!("reaped stale cores: {stale:?}");
    }

    let started = Instant::now();
    let mut core = CoreProcess::spawn(&exe, &data_dir, &config).expect("拉起内核");
    println!(
        "spawned pid={} in {}ms",
        core.pid(),
        started.elapsed().as_millis()
    );

    let client = CoreClient::new(control_port, "e2e-secret");
    let ready = client
        .wait_ready(Duration::from_secs(20), || core.alive())
        .await;
    match ready {
        Ok(()) => println!("ready in {}ms", started.elapsed().as_millis()),
        Err(error) => {
            eprintln!("内核没起来: {error}");
            for line in core.logs().iter().take(10) {
                eprintln!("  [{}] {}", line.level, line.line);
            }
            let _ = core.stop().await;
            std::process::exit(1);
        }
    }

    let version = client.version().await.expect("读版本");
    println!(
        "version: {}",
        version
            .get("version")
            .and_then(|value| value.as_str())
            .unwrap_or("?")
    );

    let proxies = client.proxies().await.expect("读代理列表");
    if let Some(map) = proxies.get("proxies").and_then(|value| value.as_object()) {
        let groups: Vec<&String> = map
            .iter()
            .filter(|(_, item)| item.get("all").is_some())
            .map(|(name, _)| name)
            .collect();
        println!("proxies: {} entries, groups={groups:?}", map.len());
        if let Some(group) = map.get("GAME") {
            let members = group
                .get("all")
                .and_then(|value| value.as_array())
                .cloned()
                .unwrap_or_default();
            println!("GAME members={}", members.len());
        }
    }

    let (download, upload) = client.traffic_totals().await.expect("读流量");
    println!("traffic: download={download} upload={upload}");

    // 让内核真走一次节点测速：这条最能说明配置被内核接受了。
    let first: Vec<String> = built
        .config
        .proxies
        .iter()
        .filter_map(|proxy| {
            proxy
                .get("name")
                .and_then(|value| value.as_str())
                .map(str::to_string)
        })
        .take(1)
        .collect();
    if let Some(name) = first.first() {
        match client
            .proxy_delay(name, "https://www.gstatic.com/generate_204", 5000)
            .await
        {
            Ok(delay) => println!("delay({name}) = {delay}ms"),
            Err(error) => println!("delay({name}) 失败: {error}"),
        }
    }

    let stopped = Instant::now();
    core.stop().await.expect("停止内核");
    println!("stopped in {}ms", stopped.elapsed().as_millis());
    println!("alive_after_stop={}", core.alive());
    let survivors = reap_stale(&exe, None);
    println!("survivors_after_stop={:?}", survivors);
    let _ = std::fs::remove_dir_all(&data_dir);
}
