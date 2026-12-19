//! 管理员权限判定。
//!
//! TUN 模式要建虚拟网卡，没有管理员权限内核起不来。旧版用 PowerShell 调
//! `WindowsPrincipal.IsInRole(Administrator)`（一次一两秒），这里直接读进程令牌。

use std::sync::OnceLock;
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

fn query_elevated() -> bool {
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation: TOKEN_ELEVATION = std::mem::zeroed();
        let mut size = 0_u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut elevation as *mut _ as *mut std::ffi::c_void,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        );
        CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
}

/// 当前进程是否以管理员身份运行。进程启动后不会变，缓存一次。
pub fn is_elevated() -> bool {
    static CACHE: OnceLock<bool> = OnceLock::new();
    *CACHE.get_or_init(query_elevated)
}

/// 以管理员身份重新启动当前程序（UAC 提权）。
///
/// 走 `ShellExecuteW` 的 `runas` 动词：由系统弹 UAC，用户在提示框点"是"才提权，
/// 点"否"返回 false，原进程不受影响。返回 true 表示新进程已拉起，
/// 调用方应当把当前实例退掉（否则两个实例会抢端口）。
pub fn restart_elevated(exe_path: &str, args: &str) -> bool {
    shell_execute("runas", exe_path, args)
}

/// 用默认关联程序打开文件或链接（安装包、发布页都走这条）。
///
/// 不自己 spawn：NSIS 安装包需要 UAC 时由系统弹框，直接 CreateProcess 会被拒绝；
/// 走 shell 还能继承系统的"以管理员身份运行"提示，链接也由默认浏览器接管。
pub fn open_file(file_path: &str, args: &str) -> bool {
    shell_execute("open", file_path, args)
}

/// 在资源管理器里定位并选中这个文件（下载日志后把文件直接亮给用户）。
pub fn reveal_in_folder(file_path: &str) -> bool {
    let args = format!("/select,\"{}\"", file_path.replace('"', ""));
    shell_execute("open", "explorer.exe", &args)
}

fn shell_execute(verb: &str, file_path: &str, args: &str) -> bool {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }
    let verb = wide(verb);
    let file = wide(file_path);
    let params = wide(args);
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            params.as_ptr(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // ShellExecuteW 的返回值 <= 32 表示失败（含用户取消 UAC、文件不存在）。
    result as isize > 32
}
