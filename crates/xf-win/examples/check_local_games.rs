//! 对拍工具：本机游戏扫描 + 注册表程序统计。

fn main() {
    let started = std::time::Instant::now();
    let games = xf_win::local_games::scan_steam_games("");
    let elapsed = started.elapsed();
    println!("games={} elapsed_ms={}", games.len(), elapsed.as_millis());
    for game in &games {
        println!(
            "  {} | {} | {} | {}",
            game.id, game.name, game.exe_name, game.source
        );
    }
    let started = std::time::Instant::now();
    let programs = xf_win::registry::programs();
    let elapsed = started.elapsed();
    println!(
        "registry_programs={} elapsed_ms={}",
        programs.len(),
        elapsed.as_millis()
    );
    // 抽三个带安装目录的条目看看解析结果。
    for item in programs
        .iter()
        .filter(|item| !item.install_location.is_empty())
        .take(3)
    {
        println!("  {} -> {}", item.display_name, item.install_location);
    }
}
