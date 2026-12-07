//! 对拍工具：打印 Steam 根目录、库目录与已安装游戏。

fn main() {
    let info = xf_win::steam::steam_info("");
    println!("installed={}", info.installed);
    if let Some(path) = &info.steam_path {
        println!("root={}", path.display());
    }
    if let Some(exe) = &info.steam_exe {
        println!("exe={}", exe.display());
    }
    let libraries = xf_win::steam::steam_libraries("");
    println!("libraries={}", libraries.len());
    for library in &libraries {
        println!("  library={}", library.display());
    }
    let apps = xf_win::steam::list_steam_apps("");
    println!("apps={}", apps.len());
    for app in apps.iter().take(15) {
        println!("  {} | {} | {}", app.appid, app.name, app.dir.display());
    }
}
