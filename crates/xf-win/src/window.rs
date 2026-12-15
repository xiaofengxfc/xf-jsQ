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
pub fn exit_message_loop(thread_id: u32) {
    if thread_id == 0 {
        return;
    }
    unsafe {
        PostThreadMessageW(thread_id, WM_QUIT, 0, 0);
    }
}
