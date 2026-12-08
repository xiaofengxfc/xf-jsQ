//! Steam 安装识别。
//!
//! 三件事：从注册表/常见路径找 Steam 根目录、解析 `libraryfolders.vdf` 找到所有库盘、
//! 读 `appmanifest_*.acf` 认已完整安装的游戏。
//!
//! 旧版用 `reg query` 拿安装路径，这里用 winreg 直读。
//! 启动仍然走 `steam://` 协议：客户端以管理员跑 TUN 时，直接 spawn 游戏 exe 会让游戏
//! 继承管理员权限，Steam 客户端的进程通信被拦，游戏会报
//! "This game requires you to be logged into Steam while playing"。

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};
use winreg::RegKey;

/// 这些是 Steam 自带的工具目录，不是游戏。
const SKIP_STEAM_DIRS: [&str; 7] = [
    "steamworks shared",
    "steamworks common redistributables",
    "steam controller configs",
    "steam linux runtime",
    "proton",
    "proton hotfix",
    "proton experimental",
];

const FALLBACK_ROOTS: [&str; 5] = [
    "C:\\Program Files (x86)\\Steam",
    "C:\\Program Files\\Steam",
    "D:\\Steam",
    "D:\\Program Files (x86)\\Steam",
    "E:\\Steam",
];

const CACHE_TTL: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AppManifest {
    pub appid: Option<String>,
    pub name: String,
    pub install_dir: String,
    pub state_flags: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SteamApp {
    pub appid: String,
    pub name: String,
    pub install_dir: String,
    pub library: PathBuf,
    pub dir: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SteamInfo {
    pub installed: bool,
    pub steam_path: Option<PathBuf>,
    pub steam_exe: Option<PathBuf>,
}

/// 清掉首尾引号和空白。
fn clean_path(value: &str) -> String {
    let trimmed = value.trim();
    let trimmed = trimmed.trim_matches('"');
    trimmed.trim().to_string()
}

fn file_name_of(value: &str) -> String {
    value
        .replace('/', "\\")
        .rsplit('\\')
        .next()
        .unwrap_or(value)
        .to_string()
}

/// 解析 `appmanifest_*.acf`。
pub fn parse_app_manifest(text: &str) -> AppManifest {
    AppManifest {
        appid: find_quoted(text, "appid"),
        name: find_quoted(text, "name").unwrap_or_default(),
        install_dir: find_quoted(text, "installdir").unwrap_or_default(),
        state_flags: find_quoted(text, "StateFlags")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0),
    }
}

/// VDF 的取值形式固定是 `"键"  "值"`，逐个找键名就够了，不需要完整 VDF 解析器。
fn find_quoted(text: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    for (position, _) in text.match_indices(needle.as_str()) {
        let after = text[position + needle.len()..].trim_start();
        let Some(stripped) = after.strip_prefix('"') else {
            continue;
        };
        let Some(end) = stripped.find('"') else {
            continue;
        };
        return Some(stripped[..end].to_string());
    }
    None
}

/// `libraryfolders.vdf` 里登记的所有库路径。
pub fn parse_library_paths(vdf: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (position, _) in vdf.match_indices("\"path\"") {
        let after = vdf[position + "\"path\"".len()..].trim_start();
        let Some(stripped) = after.strip_prefix('"') else {
            continue;
        };
        let Some(end) = stripped.find('"') else {
            continue;
        };
        // VDF 里的路径是双反斜杠转义的。
        let path = stripped[..end].replace("\\\\", "\\");
        if !path.is_empty() && !out.contains(&path) {
            out.push(path);
        }
    }
    out
}

/// StateFlags 4 = 完整安装。只下载了一半的目录不当作已安装，避免启动一个空壳。
pub fn is_fully_installed(state_flags: u32) -> bool {
    state_flags & 4 != 0
}

pub fn should_skip_dir(install_dir: &str) -> bool {
    let lowered = install_dir.to_lowercase();
    SKIP_STEAM_DIRS.iter().any(|item| *item == lowered)
}

/// 解析用户给的路径：可以是 Steam 根目录，也可以直接是 steam.exe。
pub fn resolve_steam_root(input: &str) -> Option<PathBuf> {
    let text = clean_path(input);
    if text.is_empty() {
        return None;
    }
    let mut target = PathBuf::from(&text);
    if !target.exists() {
        return None;
    }
    if target.is_file() {
        target = target.parent()?.to_path_buf();
    }
    // 用户可能直接给了 steam.exe，也可能给了上层目录，两种都试一下。
    let parent = target.parent().map(Path::to_path_buf);
    std::iter::once(target).chain(parent).find(|candidate| {
        candidate.join("steam.exe").is_file() || candidate.join("Steam.exe").is_file()
    })
}

pub fn steam_exe_path(root: &Path) -> Option<PathBuf> {
    for name in ["steam.exe", "Steam.exe"] {
        let candidate = root.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn reg_string(key: RegKey, path: &str, value: &str) -> Option<String> {
    let subkey = key.open_subkey_with_flags(path, KEY_READ).ok()?;
    let text: String = subkey.get_value(value).ok()?;
    let text = text.trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

fn registry_candidates() -> Vec<String> {
    let mut out = Vec::new();
    if let Some(found) = reg_string(
        RegKey::predef(HKEY_CURRENT_USER),
        "Software\\Valve\\Steam",
        "SteamPath",
    ) {
        out.push(found.replace('/', "\\"));
    }
    for path in [
        "SOFTWARE\\WOW6432Node\\Valve\\Steam",
        "SOFTWARE\\Valve\\Steam",
    ] {
        if let Some(found) = reg_string(RegKey::predef(HKEY_LOCAL_MACHINE), path, "InstallPath") {
            out.push(found.replace('/', "\\"));
        }
    }
    out
}

struct RootCache {
    at: Option<Instant>,
    root: Option<PathBuf>,
}

static ROOT_CACHE: Mutex<RootCache> = Mutex::new(RootCache {
    at: None,
    root: None,
});

/// 找 Steam 根目录：先注册表，再常见安装路径。
pub fn find_steam_root() -> Option<PathBuf> {
    {
        let cache = match ROOT_CACHE.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(at) = cache.at {
            if at.elapsed() < CACHE_TTL {
                return cache.root.clone();
            }
        }
    }
    let mut candidates = registry_candidates();
    candidates.extend(FALLBACK_ROOTS.iter().map(|item| item.to_string()));
    let mut found = None;
    for candidate in candidates {
        if let Some(root) = resolve_steam_root(&candidate) {
            found = Some(root);
            break;
        }
    }
    let mut cache = match ROOT_CACHE.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    cache.at = Some(Instant::now());
    cache.root = found.clone();
    found
}

pub fn steam_info(custom_path: &str) -> SteamInfo {
    let root = resolve_steam_root(custom_path).or_else(find_steam_root);
    match root {
        Some(root) => SteamInfo {
            installed: true,
            steam_exe: steam_exe_path(&root),
            steam_path: Some(root),
        },
        None => SteamInfo::default(),
    }
}

/// 所有 Steam 库目录（含 `libraryfolders.vdf` 里登记的其它盘）。
///
/// Windows 路径大小写不敏感：vdf 里登记的 `D:\Steam` 和注册表的 `d:\steam` 是同一个库，
/// 不去重会把同一个库扫两遍，游戏在列表里重复出现。
pub fn steam_libraries(custom_path: &str) -> Vec<PathBuf> {
    let info = steam_info(custom_path);
    let Some(root) = info.steam_path else {
        return Vec::new();
    };
    let mut candidates: Vec<PathBuf> = vec![root.clone()];
    if let Ok(text) = std::fs::read_to_string(root.join("steamapps").join("libraryfolders.vdf")) {
        candidates.extend(parse_library_paths(&text).into_iter().map(PathBuf::from));
    }
    let mut seen: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for candidate in candidates {
        // 只认确实带 steamapps 的库。
        if !candidate.join("steamapps").is_dir() {
            continue;
        }
        let key = candidate
            .to_string_lossy()
            .replace('/', "\\")
            .to_lowercase();
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        out.push(candidate);
    }
    out
}

/// 列出所有已完整安装的 Steam 游戏。
pub fn list_steam_apps(custom_path: &str) -> Vec<SteamApp> {
    let mut apps = Vec::new();
    for library in steam_libraries(custom_path) {
        let steamapps = library.join("steamapps");
        let Ok(entries) = std::fs::read_dir(&steamapps) else {
            continue;
        };
        for entry in entries.flatten() {
            let file_name = entry.file_name().to_string_lossy().to_string();
            let lowered = file_name.to_lowercase();
            if !lowered.starts_with("appmanifest_") || !lowered.ends_with(".acf") {
                continue;
            }
            let appid_from_name: String = file_name
                .trim_start_matches("appmanifest_")
                .trim_end_matches(".acf")
                .chars()
                .filter(|character| character.is_ascii_digit())
                .collect();
            let Ok(text) = std::fs::read_to_string(entry.path()) else {
                continue;
            };
            let manifest = parse_app_manifest(&text);
            let appid = manifest.appid.clone().unwrap_or(appid_from_name);
            if appid.is_empty() {
                continue;
            }
            if manifest.install_dir.is_empty() || should_skip_dir(&manifest.install_dir) {
                continue;
            }
            if !is_fully_installed(manifest.state_flags) {
                continue;
            }
            let dir = steamapps.join("common").join(&manifest.install_dir);
            if !dir.is_dir() {
                continue;
            }
            let name = if manifest.name.is_empty() {
                manifest.install_dir.clone()
            } else {
                manifest.name.clone()
            };
            apps.push(SteamApp {
                appid,
                name,
                install_dir: manifest.install_dir,
                library: library.clone(),
                dir,
            });
        }
    }
    apps
}

/// 参与匹配的游戏信息。刻意不依赖 xf-core 的 Game 类型，保持平台层独立。
#[derive(Debug, Clone, Copy, Default)]
pub struct GameMatch<'a> {
    pub steam_folders: &'a [String],
    pub path_hints: &'a [String],
    pub name: &'a str,
    pub detected_path: Option<&'a str>,
    /// 清单里写着的 appid：命中就等于确定是这款游戏，比任何名字比对都可靠。
    pub steam_app_id: Option<u64>,
}

/// 按清单里的 steamFolders / pathHints / 名称给每个候选打分，取最高分。
pub fn find_steam_app(apps: &[SteamApp], game: GameMatch<'_>) -> Option<(SteamApp, i32)> {
    let mut wanted: Vec<String> = Vec::new();
    for item in game.steam_folders.iter() {
        let value = item.trim().to_lowercase();
        if !value.is_empty() && !wanted.contains(&value) {
            wanted.push(value);
        }
    }
    for hint in game.path_hints.iter() {
        let value = file_name_of(hint).trim().to_lowercase();
        if !value.is_empty() && !wanted.contains(&value) {
            wanted.push(value);
        }
    }
    let name = game.name.trim().to_lowercase();
    let detected = game
        .detected_path
        .map(|path| path.replace('/', "\\").to_lowercase());

    let mut best: Option<(SteamApp, i32)> = None;
    for app in apps {
        let folder = app.install_dir.to_lowercase();
        let app_name = app.name.to_lowercase();
        let mut score = 0;
        // appid 是唯一确定的身份：清单里 500 多条只有 appid 没有别的线索，
        // 而 Steam 的 appmanifest 名字是英文、清单名字多是中文，名字比对根本没有机会。
        if let (Some(wanted_id), Ok(app_id)) = (game.steam_app_id, app.appid.trim().parse::<u64>())
        {
            if wanted_id == app_id {
                score += 1000;
            }
        }
        if wanted.contains(&folder) {
            score += 100;
        }
        if wanted.contains(&app_name) {
            score += 60;
        }
        if !name.is_empty() && app_name == name {
            score += 80;
        }
        if !name.is_empty() && app_name.contains(&name) {
            score += 20;
        }
        if let Some(detected) = detected.as_deref() {
            let dir = app.dir.to_string_lossy().replace('/', "\\").to_lowercase();
            let detected = detected.replace('/', "\\").to_lowercase();
            // 补分隔符再比：`...\common\Game` 不该命中 `...\common\Game2\x.exe`。
            let prefix = if dir.ends_with('\\') {
                dir
            } else {
                format!("{dir}\\")
            };
            if detected.starts_with(&prefix) {
                score += 90;
            }
        }
        if score > 0 {
            let better = match &best {
                Some((_, best_score)) => score > *best_score,
                None => true,
            };
            if better {
                best = Some((app.clone(), score));
            }
        }
    }
    best
}

/// 校验用户选的可执行文件。
pub fn validate_executable(file_path: &str) -> Result<PathBuf, String> {
    let text = clean_path(file_path);
    let path = PathBuf::from(&text);
    if !path.exists() {
        return Err(format!("路径不存在: {}", path.display()));
    }
    if !path.is_file() {
        return Err("请选择一个可执行文件".to_string());
    }
    let is_exe = path
        .extension()
        .map(|ext| ext.to_string_lossy().eq_ignore_ascii_case("exe"))
        .unwrap_or(false);
    if !is_exe {
        return Err("请选择 .exe 可执行文件".to_string());
    }
    Ok(path)
}

/// 用 shell 打开 `steam://` 链接（避免子进程继承管理员权限）。
pub fn launch_shell(target: &str) -> std::io::Result<u32> {
    let child = std::process::Command::new("explorer.exe")
        .arg(target)
        .spawn()?;
    Ok(child.id())
}

pub fn launch_steam_game(appid: &str) -> Result<String, String> {
    let id = appid.trim();
    if id.is_empty() || !id.chars().all(|character| character.is_ascii_digit()) {
        return Err(format!("Steam appid 无效: {id}"));
    }
    let url = format!("steam://rungameid/{id}");
    launch_shell(&url).map_err(|error| error.to_string())?;
    Ok(url)
}
