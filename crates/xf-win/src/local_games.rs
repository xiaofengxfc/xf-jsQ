//! 本机游戏扫描：Steam 各库的 appmanifest + `steamapps/common` 下没登记的目录。
//!
//! 目的：游戏库要显示本机真正下载了的游戏，而不是只显示内置清单里那几百款。
//! 难点是"在游戏目录里挑出本体 exe"——目录里还躺着反作弊、安装器、运行库、崩溃上报器。

use crate::steam::{list_steam_apps, steam_libraries};
use std::path::{Path, PathBuf};

const MAX_DEPTH: usize = 3;
const MIN_EXE_BYTES: u64 = 64 * 1024;

const SKIP_DIRS: [&str; 21] = [
    "steamworks shared",
    "steamworks common redistributables",
    "steam controller configs",
    "steam linux runtime",
    "proton",
    "proton hotfix",
    "proton experimental",
    "_commonredist",
    "commonredist",
    "redist",
    "redistributables",
    "directx",
    "dotnet",
    "support",
    "installers",
    "easyanticheat",
    "battleye",
    "compiler",
    "node_modules",
    "sdk",
    "toolchain",
];

/// 只有工具类目录里的 exe 整体跳过；游戏自己的 mod 目录可能还有启动器，不能一刀切。
const TOOL_DIRS: [&str; 7] = [
    "compiler",
    "node_modules",
    "sdk",
    "toolchain",
    ".git",
    "redist",
    "_commonredist",
];

const TONES: [&str; 8] = [
    "#5b7cfa", "#3aa675", "#d8862c", "#b8568c", "#2f8fb3", "#7b61c9", "#c05a4a", "#4d8a2f",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalGame {
    pub id: String,
    pub appid: Option<String>,
    pub name: String,
    pub folder: String,
    pub dir: PathBuf,
    pub exe_path: PathBuf,
    pub exe_name: String,
    /// `steam`（读到了 manifest）或 `steam-folder`（只在 common 下有目录）。
    pub source: String,
    pub registered: bool,
    pub short: String,
    pub category: String,
    pub tone: String,
}

/// 归一化成"只剩小写字母、数字与汉字，其余变空格"的形式，用于宽松比较。
pub fn normalize(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut last_space = true;
    for character in value.trim().to_lowercase().chars() {
        let keep = character.is_ascii_alphanumeric() || is_cjk(character);
        if keep {
            out.push(character);
            last_space = false;
        } else if !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    out.trim_end().to_string()
}

fn is_cjk(character: char) -> bool {
    matches!(character as u32, 0x4E00..=0x9FA5)
}

/// 图标色块上的缩写：优先取名字里第一段 2 个字符以上的英文/数字。
pub fn short_of(name: &str) -> String {
    let text = name.trim();
    if text.is_empty() {
        return "?".to_string();
    }
    let ascii: String = text
        .chars()
        .skip_while(|character| !character.is_ascii_alphanumeric())
        .take_while(|character| character.is_ascii_alphanumeric())
        .collect();
    if ascii.chars().count() >= 2 {
        return ascii.chars().take(3).collect::<String>().to_uppercase();
    }
    text.chars().take(1).collect()
}

/// 名字 → 稳定的配色（同一款游戏每次启动颜色一致）。
pub fn tone_of(name: &str) -> String {
    let mut sum: u32 = 0;
    for character in name.chars() {
        sum = (sum + character as u32) % 9973;
    }
    TONES[(sum as usize) % TONES.len()].to_string()
}

pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut last_dash = true;
    for character in name.to_lowercase().chars() {
        if character.is_ascii_alphanumeric() || is_cjk(character) {
            out.push(character);
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    let slug: String = trimmed.chars().take(24).collect();
    if slug.is_empty() {
        "game".to_string()
    } else {
        slug
    }
}

/// 目录路径 → 短 id 后缀，避免同名不同盘的目录撞 id。
pub fn hash_of(text: &str) -> String {
    let mut hash: i32 = 0;
    for character in text.chars() {
        hash = hash.wrapping_mul(31).wrapping_add(character as i32);
    }
    let value = hash.unsigned_abs();
    to_base36(value).chars().take(5).collect()
}

fn to_base36(mut value: u32) -> String {
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    if value == 0 {
        return "0".to_string();
    }
    let mut out = Vec::new();
    while value > 0 {
        out.push(DIGITS[(value % 36) as usize]);
        value /= 36;
    }
    out.reverse();
    String::from_utf8_lossy(&out).to_string()
}

/// 反作弊、安装器、运行库、崩溃上报器都不算游戏本体。
pub fn is_skippable_exe(file_name: &str) -> bool {
    let lowered = file_name.trim().to_lowercase();
    let Some(stem) = lowered.strip_suffix(".exe") else {
        return false;
    };
    if stem.contains("crash") {
        return true;
    }
    if stem.starts_with("unins") && stem[5..].chars().all(|c| c.is_ascii_digit()) {
        return true;
    }
    for exact in [
        "uninstall",
        "setup",
        "install",
        "installer",
        "dxsetup",
        "dxwebsetup",
        "oalinst",
        "steamerrorreporter",
        "steamservice",
        "steamwebhelper",
        "notification_helper",
        "tsc",
        "node",
        "python",
        "python3",
        "java",
        "javaw",
        "git",
        "bash",
        "sh",
        "cmd",
        "powershell",
        "7z",
        "7za",
        "curl",
        "wget",
    ] {
        if stem == exact {
            return true;
        }
    }
    for prefix in [
        "vcredist",
        "vc_redist",
        "directx",
        "dotnet",
        "ndp",
        "ue4prereqsetup",
        "ue5prereqsetup",
        "easyanticheat",
        "eac_",
        "battleye",
        "steamworks",
    ] {
        if stem.starts_with(prefix) {
            return true;
        }
    }
    false
}

/// 在游戏目录里挑最像游戏本体的可执行文件。
///
/// 评分 = 体积（越大越可能是本体）- 深度（越浅越可能是本体），名字与目录名/线索相符再加分。
pub fn pick_game_executable(directory: &Path, hints: &[String]) -> Option<PathBuf> {
    if !directory.is_dir() {
        return None;
    }
    let mut wanted: Vec<String> = hints
        .iter()
        .map(|item| normalize(item))
        .chain(std::iter::once(normalize(
            &directory
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_default(),
        )))
        .filter(|item| !item.is_empty())
        .collect();
    wanted.dedup();

    let mut queue: Vec<(PathBuf, usize)> = vec![(directory.to_path_buf(), 0)];
    let mut best: Option<(PathBuf, f64)> = None;
    while !queue.is_empty() {
        let (current, depth) = queue.remove(0);
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
                let lowered = name.to_lowercase();
                let blocked =
                    SKIP_DIRS.contains(&lowered.as_str()) || TOOL_DIRS.contains(&lowered.as_str());
                if depth < MAX_DEPTH && !blocked {
                    queue.push((path, depth + 1));
                }
                continue;
            }
            if !name.to_lowercase().ends_with(".exe") || is_skippable_exe(&name) {
                continue;
            }
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if !metadata.is_file() || metadata.len() < MIN_EXE_BYTES {
                continue;
            }
            let stem = normalize(name.trim_end_matches(".exe"));
            let mut score = (metadata.len() as f64).log10() * 4.0 - depth as f64 * 3.0;
            if wanted
                .iter()
                .any(|item| stem.contains(item) || item.contains(&stem))
            {
                score += 40.0;
            }
            let better = match &best {
                Some((_, best_score)) => score > *best_score,
                None => true,
            };
            if better {
                best = Some((path, score));
            }
        }
    }
    best.map(|(path, _)| path)
}

/// 扫描本机 Steam 游戏：先读 appmanifest（能拿到 appid，可走 Steam 启动），
/// 再补扫 common 下没有 manifest 的目录（已下载但 Steam 没登记的也让它进游戏库）。
pub fn scan_steam_games(steam_root: &str) -> Vec<LocalGame> {
    let apps = list_steam_apps(steam_root);
    let mut covered: Vec<String> = apps.iter().map(|app| normalize_path(&app.dir)).collect();
    let mut games: Vec<LocalGame> = Vec::new();
    let mut seen_exe: Vec<String> = Vec::new();
    let mut seen_ids: Vec<String> = Vec::new();

    for app in &apps {
        let hints = vec![app.install_dir.clone(), app.name.clone()];
        let Some(exe_path) = pick_game_executable(&app.dir, &hints) else {
            continue;
        };
        let id = format!("steam-{}", app.appid);
        let exe_key = normalize_path(&exe_path);
        if seen_exe.contains(&exe_key) || seen_ids.contains(&id) {
            continue;
        }
        seen_exe.push(exe_key);
        seen_ids.push(id.clone());
        let name = if app.name.is_empty() {
            app.install_dir.clone()
        } else {
            app.name.clone()
        };
        games.push(LocalGame {
            id,
            appid: Some(app.appid.clone()),
            name: name.clone(),
            folder: app.install_dir.clone(),
            dir: app.dir.clone(),
            exe_name: file_name_of(&exe_path),
            exe_path,
            source: "steam".to_string(),
            registered: true,
            short: short_of(&name),
            category: "本机游戏".to_string(),
            tone: tone_of(&name),
        });
    }

    for library in steam_libraries(steam_root) {
        let common = library.join("steamapps").join("common");
        let Ok(entries) = std::fs::read_dir(&common) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
                continue;
            }
            if SKIP_DIRS.contains(&name.to_lowercase().as_str()) {
                continue;
            }
            let dir = common.join(&name);
            let dir_key = normalize_path(&dir);
            if covered.contains(&dir_key) {
                continue;
            }
            let Some(exe_path) = pick_game_executable(&dir, std::slice::from_ref(&name)) else {
                continue;
            };
            let exe_key = normalize_path(&exe_path);
            if seen_exe.contains(&exe_key) {
                continue;
            }
            seen_exe.push(exe_key);
            covered.push(dir_key.clone());
            let display = name.replace('_', " ");
            let display = display.split_whitespace().collect::<Vec<_>>().join(" ");
            let id = format!("local-{}-{}", slugify(&name), hash_of(&dir_key));
            if seen_ids.contains(&id) {
                continue;
            }
            seen_ids.push(id.clone());
            games.push(LocalGame {
                id,
                appid: None,
                name: display.clone(),
                folder: name.clone(),
                dir,
                exe_name: file_name_of(&exe_path),
                exe_path,
                source: "steam-folder".to_string(),
                registered: false,
                short: short_of(&display),
                category: "本机游戏".to_string(),
                tone: tone_of(&display),
            });
        }
    }
    games
}

fn normalize_path(path: &Path) -> String {
    path.to_string_lossy().replace('/', "\\").to_lowercase()
}

fn file_name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default()
}
