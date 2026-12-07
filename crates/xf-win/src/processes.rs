//! 进程快照与游戏进程识别。
//!
//! 一次取全表再按「exe 名 / 安装目录」判断游戏有没有在跑。
//! 旧版每个进程名起一次 `tasklist`，进程名对不上就完全识别不到（启动器拉起的游戏就是这样），
//! 而且 spawnSync 一次要几百毫秒，连着查几个名字就把主线程占住了。

use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessEntry {
    /// 进程号；0 表示不是从快照里来的（测试构造的假条目）。
    pub pid: u32,
    /// 小写、不含 `.exe`，用于和清单里的进程名比较。
    pub name: String,
    /// 小写、含 `.exe`。
    pub exe: String,
    /// 完整路径；权限不足时为空（和 `Get-Process` 一样拿不到系统进程的路径）。
    pub path: String,
}

impl ProcessEntry {
    pub fn new(name: &str, path: &str) -> Self {
        let normalized = normalize_process_name(name);
        Self {
            pid: 0,
            exe: format!("{normalized}.exe"),
            name: normalized,
            path: path.to_string(),
        }
    }
}

/// 把任意进程写法（带不带 `.exe`、大小写、完整路径）归一成比较用的名字。
pub fn normalize_process_name(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let base = trimmed
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(trimmed)
        .to_lowercase();
    base.strip_suffix(".exe").unwrap_or(&base).to_string()
}

fn normalize_dir(value: &str) -> String {
    let text = value.trim().replace('/', "\\");
    let text = text.trim_end_matches('\\').to_lowercase();
    text
}

/// 进程可执行文件是否在任意一个游戏目录下（含子目录）。
pub fn is_under_dirs(file_path: &str, dirs: &[String]) -> bool {
    let file = file_path.trim().replace('/', "\\").to_lowercase();
    if file.is_empty() {
        return false;
    }
    for dir in dirs {
        let root = normalize_dir(dir);
        if root.is_empty() {
            continue;
        }
        if file == root || file.starts_with(&(root.clone() + "\\")) {
            return true;
        }
    }
    false
}

#[derive(Debug, Clone, Copy, Default)]
pub struct GameProcessMatcher<'a> {
    pub processes: &'a [String],
    pub dirs: &'a [String],
}

/// 在进程快照里找属于这个游戏的进程。
///
/// 命中顺序：exe 名完全匹配 → 进程路径在游戏安装目录下。
/// 名字优先，避免把同一目录下的启动器当成本体。
pub fn find_game_process<'a>(
    items: &'a [ProcessEntry],
    matcher: GameProcessMatcher<'_>,
) -> Option<&'a ProcessEntry> {
    if items.is_empty() {
        return None;
    }
    let wanted: Vec<String> = matcher
        .processes
        .iter()
        .map(|item| normalize_process_name(item))
        .filter(|item| !item.is_empty())
        .collect();
    if let Some(hit) = items.iter().find(|item| wanted.contains(&item.name)) {
        return Some(hit);
    }
    if matcher.dirs.is_empty() {
        return None;
    }
    items
        .iter()
        .find(|item| !item.path.is_empty() && is_under_dirs(&item.path, matcher.dirs))
}

fn wide_to_string(buffer: &[u16]) -> String {
    let end = buffer
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

fn process_image_path(pid: u32) -> String {
    // PROCESS_QUERY_LIMITED_INFORMATION：权限要求比 PROCESS_QUERY_INFORMATION 低，
    // 提到管理员权限的进程也拿得到路径。
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return String::new();
    }
    let mut buffer = [0_u16; 32768];
    let mut size = buffer.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), &mut size) };
    unsafe { CloseHandle(handle) };
    if ok == 0 {
        return String::new();
    }
    wide_to_string(&buffer[..size as usize])
}

/// 取一次进程快照。拿不到路径的进程只保留名字，够判断"游戏在不在跑"。
pub fn snapshot() -> Vec<ProcessEntry> {
    let mut items = Vec::new();
    let handle = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
        return items;
    }
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    let mut ok = unsafe { Process32FirstW(handle, &mut entry) };
    while ok != 0 {
        let exe_name = wide_to_string(&entry.szExeFile);
        if !exe_name.is_empty() {
            let path = process_image_path(entry.th32ProcessID);
            let mut item = ProcessEntry::new(&exe_name, &path);
            item.pid = entry.th32ProcessID;
            items.push(item);
        }
        ok = unsafe { Process32NextW(handle, &mut entry) };
    }
    unsafe { CloseHandle(handle) };
    items
}

struct Cache {
    at: Option<Instant>,
    items: Vec<ProcessEntry>,
}

static CACHE: Mutex<Cache> = Mutex::new(Cache {
    at: None,
    items: Vec::new(),
});

pub const DEFAULT_TTL: Duration = Duration::from_secs(2);

/// 带缓存的快照。状态轮询约 2 秒一次，没必要每次都重新枚举整张表。
pub fn snapshot_cached(ttl: Duration) -> Vec<ProcessEntry> {
    let mut cache = match CACHE.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    if let Some(at) = cache.at {
        if at.elapsed() < ttl && !cache.items.is_empty() {
            return cache.items.clone();
        }
    }
    let items = snapshot();
    cache.at = Some(Instant::now());
    cache.items = items.clone();
    items
}

pub fn invalidate_cache() {
    let mut cache = match CACHE.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    cache.at = None;
    cache.items.clear();
}

/// 结束指定进程（用于清理上一次异常退出留下的内核）。
pub fn terminate(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::FALSE;
    use windows_sys::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
    let handle = unsafe { OpenProcess(PROCESS_TERMINATE, FALSE, pid) };
    if handle.is_null() {
        return false;
    }
    let ok = unsafe { TerminateProcess(handle, 1) };
    unsafe { CloseHandle(handle) };
    ok != 0
}
