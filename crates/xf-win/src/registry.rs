//! 注册表程序扫描：从卸载表里认出已安装的游戏，找到它的安装目录。
//!
//! 旧版用 `Get-ItemProperty` 跑一次 PowerShell 把三处卸载表全读出来，一次约 1 秒。
//! 这里用 winreg 直读，并带 5 分钟缓存。

use crate::local_games::pick_game_executable;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};
use winreg::RegKey;

const UNINSTALL_PATHS: [&str; 2] = [
    "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
    "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
];
const CACHE_TTL: Duration = Duration::from_secs(300);
const MAX_EXE_DEPTH: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RegistryProgram {
    pub display_name: String,
    pub install_location: String,
    pub display_icon: String,
}

fn read_value(key: &RegKey, name: &str) -> String {
    key.get_value::<String, _>(name)
        .map(|value| value.trim().to_string())
        .unwrap_or_default()
}

fn collect(hive: RegKey, path: &str, out: &mut Vec<RegistryProgram>) {
    let Ok(root) = hive.open_subkey_with_flags(path, KEY_READ) else {
        return;
    };
    for name in root.enum_keys().flatten() {
        let Ok(entry) = root.open_subkey_with_flags(&name, KEY_READ) else {
            continue;
        };
        let display_name = read_value(&entry, "DisplayName");
        if display_name.is_empty() {
            continue;
        }
        out.push(RegistryProgram {
            install_location: read_value(&entry, "InstallLocation"),
            display_icon: read_value(&entry, "DisplayIcon"),
            display_name,
        });
    }
}

struct Cache {
    at: Option<Instant>,
    items: Vec<RegistryProgram>,
}

static CACHE: Mutex<Cache> = Mutex::new(Cache {
    at: None,
    items: Vec::new(),
});

/// 三处卸载表（HKLM 64 位 / HKLM 32 位 / HKCU）里所有带显示名的程序。
pub fn programs() -> Vec<RegistryProgram> {
    {
        let cache = match CACHE.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(at) = cache.at {
            if at.elapsed() < CACHE_TTL {
                return cache.items.clone();
            }
        }
    }
    let mut items = Vec::new();
    for path in UNINSTALL_PATHS {
        collect(RegKey::predef(HKEY_LOCAL_MACHINE), path, &mut items);
    }
    collect(
        RegKey::predef(HKEY_CURRENT_USER),
        UNINSTALL_PATHS[0],
        &mut items,
    );
    let mut cache = match CACHE.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    cache.at = Some(Instant::now());
    cache.items = items.clone();
    items
}

/// 注册表显示名折叠成「只剩字母、数字与汉字」再比。
///
/// 国际版常常把名字拆成单词（Zenless Zone Zero / Honkai: Star Rail），
/// 按原样做子串匹配永远对不上清单里写的 ZenlessZoneZero。
pub fn fold_name(value: &str) -> String {
    value
        .to_lowercase()
        .chars()
        .filter(|character| {
            character.is_ascii_alphanumeric() || matches!(*character as u32, 0x4E00..=0x9FA5)
        })
        .collect()
}

/// 注册表条目名能不能认成这款游戏：关键词折叠后做子串匹配。
pub fn registry_name_matches(keywords: &[String], display_name: &str) -> bool {
    let name = fold_name(display_name);
    if name.is_empty() {
        return false;
    }
    keywords.iter().any(|keyword| {
        let folded = fold_name(keyword);
        folded.chars().count() >= 2 && name.contains(&folded)
    })
}

/// 注册表匹配关键词：清单里没写 keywords 时，用游戏名和路径线索的目录名兜底。
pub fn registry_keywords(name: &str, path_hints: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |item: &str| {
        let trimmed = item.trim();
        if trimmed.chars().count() >= 2 && !out.iter().any(|existing| existing == trimmed) {
            out.push(trimmed.to_string());
        }
    };
    push(name);
    for hint in path_hints {
        let base = hint
            .replace('/', "\\")
            .rsplit('\\')
            .next()
            .unwrap_or(hint)
            .to_string();
        push(&base);
    }
    out
}

/// 在目录里找指定的 exe；找不到就退回"最像游戏本体"的规则。
pub fn find_executable(directory: &str, exe_names: &[String]) -> Option<PathBuf> {
    let text = directory.trim().trim_matches('"');
    if text.is_empty() {
        return None;
    }
    let path = PathBuf::from(text);
    if path.is_file() {
        let file_name = path
            .file_name()
            .map(|name| name.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let wanted: Vec<String> = exe_names.iter().map(|name| name.to_lowercase()).collect();
        if wanted.is_empty() || wanted.contains(&file_name) {
            return Some(path);
        }
        return None;
    }
    if !path.is_dir() {
        return None;
    }
    let wanted: Vec<String> = exe_names
        .iter()
        .map(|name| name.to_lowercase())
        .filter(|name| !name.is_empty())
        .collect();
    if !wanted.is_empty() {
        if let Some(found) = search_exact(&path, &wanted) {
            return Some(found);
        }
    }
    pick_game_executable(&path, &[])
}

fn search_exact(root: &Path, wanted: &[String]) -> Option<PathBuf> {
    let mut queue: Vec<(PathBuf, usize)> = vec![(root.to_path_buf(), 0)];
    while !queue.is_empty() {
        let (current, depth) = queue.remove(0);
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            let is_dir = entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false);
            if is_dir {
                if depth < MAX_EXE_DEPTH && !is_skipped_dir(&name) {
                    queue.push((entry.path(), depth + 1));
                }
                continue;
            }
            if wanted.contains(&name) {
                return Some(entry.path());
            }
        }
    }
    None
}

fn is_skipped_dir(name: &str) -> bool {
    matches!(
        name,
        "node_modules" | "$recycle.bin" | "system volume information"
    )
}

/// `DisplayIcon` 常带图标序号和引号：`"C:\game\a.exe",0`。
pub fn clean_display_icon(value: &str) -> String {
    let trimmed = value.trim().trim_matches('"');
    match trimmed.rfind(',') {
        Some(index) => trimmed[..index].trim_matches('"').to_string(),
        None => trimmed.to_string(),
    }
}

/// 从注册表认出这款游戏：先按显示名匹配，再用安装目录/图标路径找 exe。
pub fn find_in_registry(
    name: &str,
    path_hints: &[String],
    exe_names: &[String],
) -> Option<(PathBuf, String)> {
    let keywords = registry_keywords(name, path_hints);
    if keywords.is_empty() {
        return None;
    }
    for item in programs() {
        if !registry_name_matches(&keywords, &item.display_name) {
            continue;
        }
        let mut candidates: Vec<String> = Vec::new();
        if !item.install_location.is_empty() {
            candidates.push(item.install_location.clone());
        }
        let icon = clean_display_icon(&item.display_icon);
        if !icon.is_empty() {
            candidates.push(icon);
        }
        for candidate in candidates {
            if let Some(found) = find_executable(&candidate, exe_names) {
                return Some((found, "registry".to_string()));
            }
        }
    }
    None
}
