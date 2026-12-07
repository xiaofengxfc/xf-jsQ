//! Steam 识别兼容性：对照 test/steam.test.js，并补上 VDF / appmanifest 的解析断言。

use std::path::PathBuf;
use xf_win::steam::{
    find_steam_app, is_fully_installed, list_steam_apps, parse_app_manifest, parse_library_paths,
    resolve_steam_root, should_skip_dir, steam_exe_path, steam_info, steam_libraries,
    validate_executable, GameMatch, SteamApp,
};

struct TempSteam {
    root: PathBuf,
}

impl TempSteam {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("xf-steam-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("steamapps").join("common")).expect("建库目录");
        std::fs::write(root.join("steam.exe"), b"MZ").expect("写 steam.exe");
        Self { root }
    }

    fn add_game(&self, appid: &str, name: &str, install_dir: &str, state_flags: u32) {
        let steamapps = self.root.join("steamapps");
        let manifest = format!(
            "\"AppState\"\n{{\n\t\"appid\"\t\t\"{appid}\"\n\t\"name\"\t\t\"{name}\"\n\t\"StateFlags\"\t\t\"{state_flags}\"\n\t\"installdir\"\t\t\"{install_dir}\"\n}}\n"
        );
        std::fs::write(steamapps.join(format!("appmanifest_{appid}.acf")), manifest)
            .expect("写清单");
        std::fs::create_dir_all(steamapps.join("common").join(install_dir)).expect("建游戏目录");
    }
}

impl Drop for TempSteam {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn app(appid: &str, name: &str, install_dir: &str) -> SteamApp {
    SteamApp {
        appid: appid.to_string(),
        name: name.to_string(),
        install_dir: install_dir.to_string(),
        library: PathBuf::from("D:\\SteamLibrary"),
        dir: PathBuf::from("D:\\SteamLibrary\\steamapps\\common").join(install_dir),
    }
}

#[test]
fn steam_root_is_recognized_from_dir_or_exe() {
    let steam = TempSteam::new("root");
    assert_eq!(
        resolve_steam_root(&steam.root.to_string_lossy()),
        Some(steam.root.clone())
    );
    let exe = steam.root.join("steam.exe");
    assert_eq!(
        resolve_steam_root(&exe.to_string_lossy()),
        Some(steam.root.clone())
    );
    // 带引号的路径（用户从资源管理器复制粘贴的）也要认。
    let quoted = format!("\"{}\"", steam.root.to_string_lossy());
    assert_eq!(resolve_steam_root(&quoted), Some(steam.root.clone()));

    let info = steam_info(&steam.root.to_string_lossy());
    assert!(info.installed);
    assert_eq!(info.steam_path, Some(steam.root.clone()));
    assert_eq!(info.steam_exe, Some(exe));
    assert!(steam_exe_path(&steam.root).is_some());
}

#[test]
fn invalid_paths_are_not_steam() {
    assert!(resolve_steam_root("Z:\\definitely-not-steam").is_none());
    assert!(resolve_steam_root("").is_none());
    assert!(resolve_steam_root("   ").is_none());
}

#[test]
fn executable_validation_rejects_non_exe() {
    let dir = std::env::temp_dir().join(format!("xf-exe-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建目录");
    let text = dir.join("readme.txt");
    std::fs::write(&text, b"x").expect("写文件");
    let error = validate_executable(&text.to_string_lossy()).expect_err("应拒绝");
    assert!(error.contains(".exe"), "{error}");

    let missing = dir.join("missing.exe");
    let error = validate_executable(&missing.to_string_lossy()).expect_err("应拒绝");
    assert!(error.contains("不存在"), "{error}");

    let exe = dir.join("game.exe");
    std::fs::write(&exe, b"MZ").expect("写 exe");
    assert!(validate_executable(&exe.to_string_lossy()).is_ok());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn manifests_parse_the_fields_we_need() {
    let text = "\"AppState\"\n{\n\t\"appid\"\t\t\"730\"\n\t\"name\"\t\t\"Counter-Strike 2\"\n\t\"StateFlags\"\t\t\"4\"\n\t\"installdir\"\t\t\"Counter-Strike Global Offensive\"\n}\n";
    let manifest = parse_app_manifest(text);
    assert_eq!(manifest.appid.as_deref(), Some("730"));
    assert_eq!(manifest.name, "Counter-Strike 2");
    assert_eq!(manifest.install_dir, "Counter-Strike Global Offensive");
    assert_eq!(manifest.state_flags, 4);
    assert!(is_fully_installed(manifest.state_flags));
    // 只下了一半的（StateFlags 不含 4）不算装好。
    assert!(!is_fully_installed(1));
    assert!(!is_fully_installed(2 | 8));
}

#[test]
fn library_paths_unescape_vdf_backslashes() {
    let vdf = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"C:\\\\Program Files (x86)\\\\Steam\"\n\t}\n\t\"1\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\SteamLibrary\"\n\t}\n}\n";
    let paths = parse_library_paths(vdf);
    assert_eq!(
        paths,
        vec![
            "C:\\Program Files (x86)\\Steam".to_string(),
            "D:\\SteamLibrary".to_string()
        ]
    );
}

#[test]
fn lists_only_fully_installed_games() {
    let steam = TempSteam::new("list");
    steam.add_game(
        "730",
        "Counter-Strike 2",
        "Counter-Strike Global Offensive",
        4,
    );
    // 半装完的：StateFlags 不含 4。
    steam.add_game("999", "Half Installed", "HalfInstalled", 1);
    // Steam 自带运行库目录要跳过。
    steam.add_game(
        "228980",
        "Steamworks Common Redistributables",
        "Steamworks Common Redistributables",
        4,
    );

    let apps = list_steam_apps(&steam.root.to_string_lossy());
    let ids: Vec<&str> = apps.iter().map(|item| item.appid.as_str()).collect();
    assert_eq!(ids, vec!["730"], "只应列出完整安装的游戏");
    assert_eq!(apps[0].name, "Counter-Strike 2");
    assert!(apps[0].dir.is_dir());
}

#[test]
fn skip_list_matches_case_insensitively() {
    assert!(should_skip_dir("Proton"));
    assert!(should_skip_dir("proton experimental"));
    assert!(!should_skip_dir("Counter-Strike Global Offensive"));
}

#[test]
fn libraries_need_a_steamapps_dir() {
    let steam = TempSteam::new("libs");
    let libraries = steam_libraries(&steam.root.to_string_lossy());
    assert_eq!(libraries.len(), 1, "自定义路径下只有它自己一个库");
    assert_eq!(libraries[0], steam.root);
}

#[test]
fn steam_app_matching_scores_folder_above_name() {
    let apps = vec![
        app("730", "Counter-Strike 2", "Counter-Strike Global Offensive"),
        app("1234", "Some Other Game", "SomeOther"),
    ];
    // steamFolders 命中安装目录：最高分。
    let hit = find_steam_app(
        &apps,
        GameMatch {
            steam_folders: &["Counter-Strike Global Offensive".to_string()],
            ..GameMatch::default()
        },
    )
    .expect("应命中");
    assert_eq!(hit.0.appid, "730");
    assert_eq!(hit.1, 100);

    // 名字一致时"完全相等 80 + 包含匹配 20"会叠加成 100。
    let by_name = find_steam_app(
        &apps,
        GameMatch {
            name: "Counter-Strike 2",
            ..GameMatch::default()
        },
    )
    .expect("应命中");
    assert_eq!(by_name.1, 100);
    assert_eq!(by_name.0.appid, "730");

    // 都对不上就是没装。
    assert!(find_steam_app(
        &apps,
        GameMatch {
            name: "eldenring",
            ..GameMatch::default()
        }
    )
    .is_none());
}

#[test]
fn detected_path_beats_name_matching() {
    let apps = vec![
        app("730", "Counter-Strike 2", "Counter-Strike Global Offensive"),
        app("7300", "Counter-Strike 2 Beta", "CS2Beta"),
    ];
    let detected = "D:\\SteamLibrary\\steamapps\\common\\CS2Beta\\game\\bin\\win64\\cs2.exe";
    let hit = find_steam_app(
        &apps,
        GameMatch {
            name: "Counter-Strike 2",
            detected_path: Some(detected),
            ..GameMatch::default()
        },
    )
    .expect("应命中");
    assert_eq!(
        hit.0.appid, "7300",
        "已探测到的安装目录应当压过名字模糊匹配"
    );
}

#[test]
fn launching_rejects_a_bad_appid() {
    assert!(xf_win::steam::launch_steam_game("").is_err());
    assert!(xf_win::steam::launch_steam_game("abc").is_err());
    assert!(xf_win::steam::launch_steam_game("73 0").is_err());
}
