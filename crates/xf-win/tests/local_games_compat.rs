//! 本机游戏扫描与注册表识别的兼容性测试。
//!
//! 对照 test/local-games.test.js，并补上注册表名称折叠的断言。

use std::path::PathBuf;
use xf_win::local_games::{
    hash_of, is_skippable_exe, normalize, pick_game_executable, scan_steam_games, short_of,
    slugify, tone_of,
};
use xf_win::registry::{
    clean_display_icon, find_executable, fold_name, registry_keywords, registry_name_matches,
};

struct TempTree {
    root: PathBuf,
}

impl TempTree {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("xf-local-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("建目录");
        Self { root }
    }

    fn file(&self, relative: &str, bytes: usize) -> PathBuf {
        let path = self.root.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("建父目录");
        }
        std::fs::write(&path, vec![0_u8; bytes]).expect("写文件");
        path
    }

    fn dir(&self, relative: &str) -> PathBuf {
        let path = self.root.join(relative);
        std::fs::create_dir_all(&path).expect("建目录");
        path
    }
}

impl Drop for TempTree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn normalize_keeps_letters_digits_and_cjk() {
    assert_eq!(normalize("Counter-Strike 2"), "counter strike 2");
    assert_eq!(normalize("绝区零_ZZZ"), "绝区零 zzz");
    assert_eq!(normalize("  "), "");
    assert_eq!(normalize("Super Animal Royale"), "super animal royale");
}

#[test]
fn short_and_tone_are_stable() {
    assert_eq!(short_of("Counter-Strike 2"), "COU");
    assert_eq!(short_of("绝区零"), "绝");
    assert_eq!(short_of(""), "?");
    // 同一名字必须每次得到同一个颜色。
    assert_eq!(tone_of("原神"), tone_of("原神"));
    assert!(tone_of("原神").starts_with('#'));
}

#[test]
fn slug_and_hash_are_filesystem_safe() {
    assert_eq!(slugify("Super Animal Royale"), "super-animal-royale");
    assert_eq!(slugify("!!!"), "game");
    assert!(slugify(&"a".repeat(80)).chars().count() <= 24);
    assert_ne!(hash_of("D:\\a"), hash_of("D:\\b"));
    assert!(hash_of("D:\\a").chars().count() <= 5);
}

#[test]
fn installers_and_redistributables_are_not_game_binaries() {
    for name in [
        "unins000.exe",
        "uninstall.exe",
        "setup.exe",
        "vcredist_x64.exe",
        "dxsetup.exe",
        "EasyAntiCheat.exe",
        "battleye_service.exe",
        "steamwebhelper.exe",
        "game_crash_reporter.exe",
        "python.exe",
        "7z.exe",
    ] {
        assert!(is_skippable_exe(name), "{name} 应被跳过");
    }
    for name in ["cs2.exe", "ZenlessZoneZero.exe", "Super Animal Royale.exe"] {
        assert!(!is_skippable_exe(name), "{name} 是游戏本体");
    }
}

#[test]
fn picking_prefers_the_biggest_shallow_executable() {
    let tree = TempTree::new("pick");
    let dir = tree.dir("Super Animal Royale");
    tree.file("Super Animal Royale/Super Animal Royale.exe", 200 * 1024);
    // 小体积的启动器与反作弊不能当本体。
    tree.file("Super Animal Royale/launcher.exe", 80 * 1024);
    tree.file("Super Animal Royale/EasyAntiCheat_setup.exe", 300 * 1024);
    // 太小的 exe 直接忽略。
    tree.file("Super Animal Royale/tiny.exe", 1024);

    let picked =
        pick_game_executable(&dir, &["Super Animal Royale".to_string()]).expect("应挑到本体");
    assert_eq!(
        picked
            .file_name()
            .map(|name| name.to_string_lossy().to_string()),
        Some("Super Animal Royale.exe".to_string())
    );
}

#[test]
fn picking_skips_tool_directories() {
    let tree = TempTree::new("tools");
    let dir = tree.dir("SomeGame");
    tree.file("SomeGame/Game.exe", 200 * 1024);
    // 运行库目录里的 exe 再大也不算本体。
    tree.file("SomeGame/_CommonRedist/vcredist_x64.exe", 900 * 1024);
    tree.file("SomeGame/redist/dotnetfx.exe", 900 * 1024);
    let picked = pick_game_executable(&dir, &[]).expect("应挑到本体");
    assert!(picked.ends_with("Game.exe"));
}

#[test]
fn missing_directory_yields_nothing() {
    let tree = TempTree::new("missing");
    assert!(pick_game_executable(&tree.root.join("nope"), &[]).is_none());
}

#[test]
fn scanning_a_fake_steam_library_finds_both_kinds() {
    let tree = TempTree::new("scan");
    let root = tree.root.clone();
    tree.file("steam.exe", 2);
    tree.dir("steamapps");
    std::fs::write(
        root.join("steamapps").join("appmanifest_730.acf"),
        "\"AppState\"\n{\n\t\"appid\"\t\t\"730\"\n\t\"name\"\t\t\"Counter-Strike 2\"\n\t\"StateFlags\"\t\t\"4\"\n\t\"installdir\"\t\t\"Counter-Strike Global Offensive\"\n}\n",
    )
    .expect("写清单");
    tree.file(
        "steamapps/common/Counter-Strike Global Offensive/game/bin/win64/cs2.exe",
        300 * 1024,
    );
    // 已下载但 Steam 没登记的目录。
    tree.file(
        "steamapps/common/Some Indie Game/GameClient.exe",
        250 * 1024,
    );

    let games = scan_steam_games(&root.to_string_lossy());
    let ids: Vec<&str> = games.iter().map(|game| game.id.as_str()).collect();
    assert!(
        ids.contains(&"steam-730"),
        "应认出登记的 Steam 游戏: {ids:?}"
    );
    assert!(
        games.iter().any(|game| game.source == "steam-folder"),
        "common 下没登记的目录也该出现"
    );
    let cs2 = games
        .iter()
        .find(|game| game.id == "steam-730")
        .expect("应有 CS2");
    assert_eq!(cs2.exe_name.to_lowercase(), "cs2.exe");
    assert!(cs2.registered);
    assert_eq!(cs2.category, "本机游戏");
}

#[test]
fn fold_name_ignores_separators() {
    // 国际版常常把名字拆成单词，折叠后才能和清单里的连写名对上。
    assert_eq!(fold_name("Zenless Zone Zero"), "zenlesszonezero");
    assert_eq!(fold_name("Honkai: Star Rail"), "honkaistarrail");
    assert_eq!(fold_name("绝区零"), "绝区零");
}

#[test]
fn registry_matching_uses_folded_substrings() {
    let keywords = vec!["ZenlessZoneZero".to_string()];
    assert!(registry_name_matches(&keywords, "Zenless Zone Zero"));
    // 折叠后是子串，所以带后缀的条目也会命中——这正是要的：
    // "Zenless Zone Zero" 与 "ZenlessZoneZero" 是同一款，后缀多半是区服/版本。
    assert!(registry_name_matches(&keywords, "Zenless Zone Zero (国服)"));
    // 名字更短的另一个游戏不该命中。
    assert!(!registry_name_matches(&keywords, "Zenless Zone"));
    // 关键词至少两个字符，避免单个字符乱命中。
    assert!(!registry_name_matches(
        &["z".to_string()],
        "Zenless Zone Zero"
    ));
    assert!(!registry_name_matches(&[], "Zenless Zone Zero"));
}

#[test]
fn registry_keywords_fall_back_to_name_and_hint_basenames() {
    let hints = vec!["D:\\Games\\ZZZ\\ZenlessZoneZero".to_string()];
    let keywords = registry_keywords("绝区零", &hints);
    assert_eq!(keywords[0], "绝区零");
    assert!(keywords.contains(&"ZenlessZoneZero".to_string()));
    // 太短的关键词被丢掉。
    assert!(!registry_keywords("A", &[]).contains(&"A".to_string()));
}

#[test]
fn display_icons_lose_their_index() {
    assert_eq!(
        clean_display_icon("\"C:\\game\\a.exe\",0"),
        "C:\\game\\a.exe"
    );
    assert_eq!(clean_display_icon("C:\\game\\a.exe"), "C:\\game\\a.exe");
    assert_eq!(clean_display_icon(""), "");
}

#[test]
fn executable_lookup_uses_the_known_name_first() {
    let tree = TempTree::new("registry-exe");
    let dir = tree.dir("SomeGame");
    tree.file("SomeGame/bin/Game.exe", 200 * 1024);
    tree.file("SomeGame/launcher.exe", 300 * 1024);
    let found =
        find_executable(&dir.to_string_lossy(), &["Game.exe".to_string()]).expect("应找到指定 exe");
    assert!(found.ends_with("Game.exe"));

    // 没给名单时退回"最像本体"的规则：目录名 SomeGame 与 Game.exe 互相包含，
    // 名字相符的 +40 分会压过体积差，所以挑的是 Game.exe 而不是更大的启动器。
    let fallback = find_executable(&dir.to_string_lossy(), &[]).expect("应有兜底");
    assert!(fallback.ends_with("Game.exe"));
}

#[test]
fn registry_programs_are_readable_on_this_machine() {
    // 只要求枚举能跑通：任何 Windows 安装都会有若干带显示名的卸载项。
    let programs = xf_win::registry::programs();
    assert!(!programs.is_empty(), "卸载表里应当有程序");
    assert!(programs.iter().any(|item| !item.display_name.is_empty()));
}
