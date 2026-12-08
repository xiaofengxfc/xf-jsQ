//! 单实例互斥。
//!
//! 两个实例同时存在会抢同一组本地端口（代理端口、控制端口），表现是
//! "连上了但打不开网页"或内核反复启动失败。旧版用 Electron 的
//! `requestSingleInstanceLock()`，这里用同名的内核对象（命名互斥量）。

use std::ffi::c_void;
use std::time::{Duration, Instant};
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

    /// 等一会儿再判定"已经在运行"。
    ///
    /// 「以管理员重启」时新进程是被旧进程拉起来的：旧进程还要断开代理、关窗口才放手，
    /// 新进程如果立刻抢锁就会失败退出，用户看到的就是"提权后什么都没启动"。
    pub fn acquire_waiting(name: &str, timeout: Duration) -> Option<Self> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(guard) = Self::acquire(name) {
                return Some(guard);
            }
            if Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(120));
        }
    }
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.handle) };
    }
}

#[cfg(test)]
mod tests {
    use super::InstanceGuard;
    use std::time::{Duration, Instant};

    fn unique_name() -> String {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|item| item.as_nanos())
            .unwrap_or(0);
        format!("Local\\xf-single-instance-test-{stamp}")
    }

    #[test]
    fn second_acquire_is_rejected_until_the_first_is_dropped() {
        let name = unique_name();
        let first = InstanceGuard::acquire(&name).expect("第一次应抢到");
        assert!(
            InstanceGuard::acquire(&name).is_none(),
            "同名互斥应拒绝第二次"
        );
        drop(first);
        assert!(InstanceGuard::acquire(&name).is_some(), "放开后应能再抢到");
    }

    #[test]
    fn waiting_acquire_gives_up_after_the_timeout() {
        let name = unique_name();
        let _held = InstanceGuard::acquire(&name).expect("第一次应抢到");
        let started = Instant::now();
        assert!(InstanceGuard::acquire_waiting(&name, Duration::from_millis(250)).is_none());
        assert!(started.elapsed() >= Duration::from_millis(250));
    }
}
