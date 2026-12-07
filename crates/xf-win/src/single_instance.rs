//! 单实例互斥。
//!
//! 两个实例同时存在会抢同一组本地端口（代理端口、控制端口），表现是
//! "连上了但打不开网页"或内核反复启动失败。旧版用 Electron 的
//! `requestSingleInstanceLock()`，这里用同名的内核对象（命名互斥量）。

use std::ffi::c_void;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows_sys::Win32::System::Threading::CreateMutexW;

/// 抢到就以守卫形式持有；进程退出（或被结束）时系统自动释放。
pub struct InstanceGuard {
    handle: HANDLE,
}

impl InstanceGuard {
    /// `name` 建议带作用域前缀，例如 `Local\\XFAccelerator`——按登录会话隔离。
    pub fn acquire(name: &str) -> Option<Self> {
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let handle =
            unsafe { CreateMutexW(std::ptr::null::<c_void>() as *const _, 0, wide.as_ptr()) };
        if handle.is_null() {
            // 创建失败（权限/内存）时按"没抢到"处理：宁可多开一个，也不要静默不启动。
            return None;
        }
        let already_exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        if already_exists {
            unsafe { CloseHandle(handle) };
            return None;
        }
        Some(Self { handle })
    }
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.handle) };
    }
}
