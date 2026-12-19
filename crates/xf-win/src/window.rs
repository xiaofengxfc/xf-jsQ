//! 主窗口的显示与消息循环退出。
//!
//! eframe/winit 在窗口隐藏后收不到 WM_PAINT，界面 `update` 不再运行，
//! 所以托盘菜单不能只靠下一帧去轮询；这里提供脱离界面帧的直接操作。

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    IsIconic, PostThreadMessageW, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW, WM_QUIT,
};

pub fn current_thread_id() -> u32 {
    unsafe { GetCurrentThreadId() }
}

/// 显示并激活主窗口（窗口之前可能被收进托盘隐藏）。
pub fn show_main_window(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    let hwnd = hwnd as HWND;
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        } else {
            ShowWindow(hwnd, SW_SHOW);
        }
        SetForegroundWindow(hwnd);
    }
}

/// 让指定线程的消息循环退出（用于优雅退出并释放托盘图标与窗口资源）。
///
/// 只投一次 `WM_QUIT` 并不可靠：winit 的 Windows 事件循环会用 `PeekMessageW`
/// 批量派发线程消息，投递时若正赶上这一轮，`WM_QUIT` 会被当成普通消息取走丢弃，
/// 循环随后继续阻塞在 `GetMessageW`。这里在后台线程里反复重投，
/// 直到进程退出（调用方另有强制退出兜底）。
pub fn exit_message_loop(thread_id: u32) {
    if thread_id == 0 {
        return;
    }
    unsafe {
        PostThreadMessageW(thread_id, WM_QUIT, 0, 0);
    }
    std::thread::spawn(move || {
        for _ in 0..50 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            unsafe {
                PostThreadMessageW(thread_id, WM_QUIT, 0, 0);
            }
        }
    });
}
