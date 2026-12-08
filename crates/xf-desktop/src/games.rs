//! 本机游戏检测与启动。
//!
//! 清单是随包分发的几百款静态数据，「已安装」要现场扫：Steam 的 appmanifest、
//! 注册表的卸载项、以及用户手动指定过的路径。启动走 Steam 或 explorer.exe，
//! 都不直接 spawn——加速时本程序常以管理员身份运行，直接拉起会让游戏继承管理员权限。

use crate::store::DataStore;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use xf_core::catalog::Game;
use xf_core::config::GameProfile;
use xf_core::settings::Settings;
use xf_win::{local_games, registry, steam};

/// 检测结果：清单游戏（带 installed 标记）+ 每个 id 的启动方式。
pub struct Detection {
    pub games: Vec<Game>,
    /// id → 已确认的可执行文件（Steam 游戏不需要，走 appid）。
    pub exes: HashMap<String, PathBuf>,
    pub installed: usize,
    /// 本机 Steam 库里认出多少个 app，界面上用来解释「为什么只有这几款」。
    pub steam_apps: usize,
}

/// 扫一遍本机：Steam 库 + 注册表 + 手动指定过的路径。
///
/// 这个函数会读磁盘、跑注册表查询，属于慢操作，调用方必须放在后台线程。
pub fn detect(store: &DataStore, settings: &Settings) -> Detection {
    let mut games = store.load_catalog();
    let steam_apps = steam::list_steam_apps(&settings.steam_path);
    let mut exes: HashMap<String, PathBuf> = HashMap::new();
    let mut matched_dirs: Vec<String> = Vec::new();

    for game in games.iter_mut() {
        let saved = settings.game_paths.get(&game.id).map(|item| item.as_str());
        if let Some((app, score)) = steam::find_steam_app(
            &steam_apps,
            steam::GameMatch {
                steam_folders: &game.steam_folders,
                path_hints: &game.path_hints,
                name: &game.name,
                detected_path: saved,
                steam_app_id: game.steam_app_id,
            },
        ) {
            // 只有"确定是这款"才算已安装：名字单向包含的假阳性（Hades 命中 Hades II、
            // Raft 命中 Roadcraft）会把 A 的 appid 写到 B 上，点 A 却启动 B。
            // 20 分是子串命中，60 分起才是目录/名字完全对上或 appid 相等。
            if score < 60 {
                // 记下这条安装目录：否则下面"本机装了但清单里没有"的循环会把它
                // 再作为 steam:<appid> 加一遍，同一款游戏在列表里出现两条。
                matched_dirs.push(app.install_dir.to_lowercase());
                continue;
            }
            game.installed = true;
            matched_dirs.push(app.install_dir.to_lowercase());
            // 名字子串命中（60 分）时以实测 appid 为准；appid 已相等就不用改。
            if score >= 80 || game.steam_app_id.is_none() {
                if let Ok(value) = app.appid.trim().parse::<u64>() {
                    game.steam_app_id = Some(value);
                }
            }
            if let Some(exe) = local_games::pick_game_executable(&app.dir, &game.path_hints) {
                exes.insert(game.id.clone(), exe);
            }
            continue;
        }
        if let Some((exe, _source)) =
            registry::find_in_registry(&game.name, &game.path_hints, &game.exe_names)
        {
            game.installed = true;
            exes.insert(game.id.clone(), exe);
            continue;
        }
        if let Some(path) = saved {
            if let Ok(exe) = steam::validate_executable(path) {
                game.installed = true;
                exes.insert(game.id.clone(), exe);
            }
        }
    }

    // 本机装了但清单里没有的 Steam 游戏也要进列表——否则「我的游戏」永远少几款。
    for app in &steam_apps {
        if matched_dirs
            .iter()
            .any(|dir| *dir == app.install_dir.to_lowercase())
        {
            continue;
        }
        let appid = app.appid.trim().to_string();
        if appid.is_empty() {
            continue;
        }
        let id = format!("steam:{appid}");
        if games.iter().any(|game| game.id == id) {
            continue;
        }
        games.push(Game {
            id: id.clone(),
            name: app.name.clone(),
            short: local_games::short_of(&app.name),
            category: "本机游戏".to_string(),
            tone: local_games::tone_of(&app.name),
            steam: true,
            steam_app_id: appid.parse::<u64>().ok(),
            steam_folders: vec![app.install_dir.clone()],
            installed: true,
            ..Default::default()
        });
        matched_dirs.push(app.install_dir.to_lowercase());
    }

    let installed = games.iter().filter(|game| game.installed).count();
    Detection {
        games,
        exes,
        installed,
        steam_apps: steam_apps.len(),
    }
}

/// 生成只加速这款游戏的分流配置。
pub fn profile_for(game: &Game, exe: Option<&Path>) -> GameProfile {
    let mut processes: Vec<String> = game.processes.clone();
    if let Some(path) = exe {
        if let Some(name) = path
            .file_name()
            .map(|value| value.to_string_lossy().to_string())
        {
            if !processes
                .iter()
                .any(|item| item.eq_ignore_ascii_case(&name))
            {
                processes.push(name);
            }
        }
    }
    let dirs = exe
        .and_then(|path| path.parent())
        .map(|dir| vec![dir.to_string_lossy().to_string()])
        .unwrap_or_default();
    GameProfile {
        id: game.id.clone(),
        name: game.name.clone(),
        processes,
        dirs,
        domains: game.domains.clone(),
    }
}

/// 启动游戏：Steam 游戏交给 Steam，其余用 explorer.exe 打开 exe。
///
/// 返回一句可以直接显示给用户的说明（「已交给 Steam 启动」/「已启动 xxx.exe」）。
pub fn launch(
    game: &Game,
    exe: Option<&Path>,
    saved_path: Option<&String>,
) -> Result<String, String> {
    // 没装却写了个 appid（清单里 500 多条天生带 appid）：拉起 `steam://rungameid/...`
    // 只会弹安装页，而用户已经先被改过系统代理了。
    if !game.installed {
        return Err(format!(
            "本机没有安装「{}」，先安装或指定它的启动程序",
            game.name
        ));
    }
    if let Some(appid) = game.steam_app_id {
        return steam::launch_steam_game(&appid.to_string())
            .map(|_| "已交给 Steam 启动".to_string());
    }
    if let Some(path) = exe {
        steam::launch_shell(&path.to_string_lossy())
            .map(|_| {
                format!(
                    "已启动 {}",
                    path.file_name().unwrap_or_default().to_string_lossy()
                )
            })
            .map_err(|error| format!("启动失败: {error}"))
    } else if let Some(saved) = saved_path {
        let path = steam::validate_executable(saved)?;
        steam::launch_shell(&path.to_string_lossy())
            .map(|_| {
                format!(
                    "已启动 {}",
                    path.file_name().unwrap_or_default().to_string_lossy()
                )
            })
            .map_err(|error| format!("启动失败: {error}"))
    } else {
        Err("还没有找到这款游戏的启动程序，可以在设置里手动指定".to_string())
    }
}

/// 这款游戏能不能直接启动（界面上据此决定按钮是否可点）。
pub fn can_launch(game: &Game, exe: Option<&Path>, saved_path: Option<&String>) -> bool {
    game.installed && (game.steam_app_id.is_some() || exe.is_some() || saved_path.is_some())
}
