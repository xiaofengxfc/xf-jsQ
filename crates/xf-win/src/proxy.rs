//! 系统代理（IE/系统级 WinINet 代理设置）的读写与还原。
//!
//! 旧版靠 `reg add` 写注册表再起一次 PowerShell 反射调用 `InternetSetOption` 让改动立刻生效。
//! 这里用 winreg 直接写，再调一次 wininet 的 `InternetSetOption` 通知系统。
//!
//! 关键点：**改之前先备份，退出/放弃恢复时一定要还原**。
//! 不还原的表现是「界面显示未连接，但浏览器和桌面应用所有请求都打不开」——
//! 注册表还指着一个已经没人监听的端口。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};
use winreg::RegKey;

const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";
const BACKUP_FILE: &str = "proxy-backup.json";

pub const DEFAULT_BYPASS: &str = "localhost;127.*;10.*;172.16.*;172.17.*;172.18.*;172.19.*;172.20.*;172.21.*;172.22.*;172.23.*;172.24.*;172.25.*;172.26.*;172.27.*;172.28.*;172.29.*;172.30.*;172.31.*;192.168.*;<local>";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProxyState {
    pub enabled: bool,
    pub server: String,
    pub bypass: String,
}

/// 一个注册表值：保留原始类型，还原时按原样写回。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawValue {
    pub kind: RawKind,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RawKind {
    Dword,
    Sz,
    Unknown,
}

fn open(read_only: bool) -> io::Result<RegKey> {
    let root = RegKey::predef(HKEY_CURRENT_USER);
    root.open_subkey_with_flags(
        KEY,
        if read_only {
            KEY_READ
        } else {
            KEY_READ | KEY_WRITE
        },
    )
}

fn read_raw(name: &str) -> Option<RawValue> {
    let key = open(true).ok()?;
    match key.get_raw_value(name) {
        Ok(value) => {
            let kind = match value.vtype {
                winreg::enums::REG_DWORD => RawKind::Dword,
                winreg::enums::REG_SZ | winreg::enums::REG_EXPAND_SZ => RawKind::Sz,
                _ => RawKind::Unknown,
            };
            let text = match kind {
                RawKind::Dword => u32::from_le_bytes(
                    value
                        .bytes
                        .get(..4)
                        .and_then(|slice| slice.try_into().ok())
                        .unwrap_or([0, 0, 0, 0]),
                )
                .to_string(),
                RawKind::Sz => String::from_utf16_lossy(
                    &value
                        .bytes
                        .chunks_exact(2)
                        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                        .take_while(|unit| *unit != 0)
                        .collect::<Vec<u16>>(),
                ),
                RawKind::Unknown => String::new(),
            };
            Some(RawValue { kind, text })
        }
        Err(_) => None,
    }
}

/// 读当前系统代理状态。
pub fn read() -> ProxyState {
    let enabled = read_raw("ProxyEnable")
        .map(|value| value.text == "1")
        .unwrap_or(false);
    ProxyState {
        enabled,
        server: read_raw("ProxyServer")
            .map(|value| value.text)
            .unwrap_or_default(),
        bypass: read_raw("ProxyOverride")
            .map(|value| value.text)
            .unwrap_or_default(),
    }
}

/// 数据目录里是否还留着一份系统代理备份（退出时据此决定要不要还原）。
pub fn has_backup(data_dir: &Path) -> bool {
    data_dir.join(BACKUP_FILE).exists()
}

/// 备份当前设置到 `<data_dir>/proxy-backup.json`。已经存在就不覆盖——
/// 否则第二次启动会把"我们自己设的代理"当成用户原始设置备份下来。
pub fn backup(data_dir: &Path) -> io::Result<PathBuf> {
    let path = data_dir.join(BACKUP_FILE);
    if path.exists() {
        return Ok(path);
    }
    fs::create_dir_all(data_dir)?;
    let mut object = serde_json::Map::new();
    for name in ["ProxyEnable", "ProxyServer", "ProxyOverride"] {
        match read_raw(name) {
            Some(value) => {
                object.insert(
                    name.to_string(),
                    serde_json::json!({
                        "type": match value.kind {
                            RawKind::Dword => "REG_DWORD",
                            RawKind::Sz => "REG_SZ",
                            RawKind::Unknown => "REG_NONE",
                        },
                        "value": value.text,
                    }),
                );
            }
            None => {
                object.insert(name.to_string(), serde_json::Value::Null);
            }
        }
    }
    let text = serde_json::to_string_pretty(&serde_json::Value::Object(object))
        .unwrap_or_else(|_| "{}".to_string());
    fs::write(&path, text)?;
    Ok(path)
}

fn write_dword(name: &str, value: u32) -> io::Result<()> {
    open(false)?.set_value(name, &value)
}

fn write_sz(name: &str, value: &str) -> io::Result<()> {
    open(false)?.set_value(name, &value)
}

/// 把系统代理指向本地内核端口。
///
/// 先写地址与例外、最后才打开开关：中途失败时系统代理仍是"关着"的状态，
/// 不会出现「代理已开、服务器却是旧值/空值」这种把用户整个网络打死的情况。
pub fn apply(server: &str, bypass: &str) -> io::Result<ProxyState> {
    write_sz("ProxyServer", server)?;
    write_sz("ProxyOverride", bypass)?;
    write_dword("ProxyEnable", 1)?;
    refresh();
    Ok(read())
}

/// 上次退出没来得及还原（崩溃、任务管理器结束、安装包 taskkill）时，启动先把注册表恢复。
///
/// 只看"备份文件在 + 当前指向 `127.0.0.1:<端口>`"：这两个条件同时成立才说明那是
/// 我们自己留下的死端口；用户自己的公司代理/机场客户端不能被误改。
pub fn recover_stale(data_dir: &Path) -> io::Result<bool> {
    let path = data_dir.join(BACKUP_FILE);
    if !path.exists() {
        return Ok(false);
    }
    let state = read();
    let looks_like_ours = state.server.trim_start().starts_with("127.0.0.1:")
        || state.server.trim_start().starts_with("localhost:");
    if !state.enabled || !looks_like_ours {
        // 备份已经对不上当前注册表：用户后来自己改了代理、或代理已经被关掉。
        // 这份旧备份不能再留——下次连接不该拿它当“原始设置”，退出时更不能拿它
        // 覆盖用户现在的配置。
        let _ = fs::remove_file(&path);
        return Ok(false);
    }
    restore(data_dir)?;
    Ok(true)
}

/// 还原到备份里的原始设置；没有备份就只是关掉代理。
///
/// 备份只有在三项都写成功之后才删：一次还原失败（注册表被策略锁住、类型不支持）
/// 却把备份删掉，用户原本的代理设置就再也回不去了。
pub fn restore(data_dir: &Path) -> io::Result<Option<ProxyState>> {
    let path = data_dir.join(BACKUP_FILE);
    if let Ok(bytes) = fs::read(&path) {
        // 去掉 UTF-8 BOM：用记事本/PowerShell 改过这个文件时 serde_json 会整份失败，
        // 那样就只剩"把代理关掉"这一条兜底，用户原来的代理设置再也回不去。
        let text = String::from_utf8_lossy(&bytes);
        let text = text.trim_start_matches('\u{feff}');
        if let Ok(serde_json::Value::Object(object)) = serde_json::from_str(text) {
            let mut failed = false;
            for name in ["ProxyEnable", "ProxyServer", "ProxyOverride"] {
                let Some(entry) = object.get(name) else {
                    continue;
                };
                let item = match entry {
                    serde_json::Value::Object(item) => item,
                    // 备份里是 null：原来注册表里没有这个值，把我们写进去的删掉还原。
                    serde_json::Value::Null => {
                        let deleted = open(false).and_then(|key| key.delete_value(name));
                        if let Err(error) = deleted {
                            if error.kind() != io::ErrorKind::NotFound {
                                failed = true;
                            }
                        }
                        continue;
                    }
                    _ => continue,
                };
                let kind = item
                    .get("type")
                    .and_then(|value| value.as_str())
                    .unwrap_or("");
                let value = item
                    .get("value")
                    .and_then(|value| value.as_str())
                    .unwrap_or("");
                let written = match kind {
                    "REG_DWORD" => write_dword(name, value.parse().unwrap_or(0)),
                    "REG_SZ" => write_sz(name, value),
                    _ => continue,
                };
                if written.is_err() {
                    failed = true;
                }
            }
            refresh();
            if failed {
                return Err(io::Error::other("还原系统代理失败（备份已保留）"));
            }
            let _ = fs::remove_file(&path);
            return Ok(Some(read()));
        }
    }
    write_dword("ProxyEnable", 0)?;
    refresh();
    // 备份文件内容坏了，留着它只会让每次退出都再关一次用户自己的代理。
    let _ = fs::remove_file(&path);
    Ok(None)
}

/// 通知系统设置变了。
///
/// 只写注册表浏览器不会立刻改用新代理：必须调 `InternetSetOption` 广播一次
/// （39 = SETTINGS_CHANGED，37 = REFRESH），否则要等用户手动打开一次 Internet 选项。
pub fn refresh() {
    use windows_sys::Win32::Networking::WinInet::{InternetSetOptionW, INTERNET_OPTION_REFRESH};
    const INTERNET_OPTION_SETTINGS_CHANGED: u32 = 39;
    unsafe {
        InternetSetOptionW(
            std::ptr::null_mut(),
            INTERNET_OPTION_SETTINGS_CHANGED,
            std::ptr::null_mut(),
            0,
        );
        InternetSetOptionW(
            std::ptr::null_mut(),
            INTERNET_OPTION_REFRESH,
            std::ptr::null_mut(),
            0,
        );
    }
}
