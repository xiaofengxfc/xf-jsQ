//! 应用身份：任务栏分组与通知归属。
//!
//! 不调用 `SetCurrentProcessExplicitAppUserModelID` 时，Windows 按 exe 名归组，
//! 托盘图标、通知、跳转列表会各算一套。旧版用 Electron 的 `app.setAppUserModelId`
//! 做同一件事。

use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;

pub fn set_app_user_model_id(app_id: &str) {
    let wide: Vec<u16> = app_id.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        SetCurrentProcessExplicitAppUserModelID(wide.as_ptr());
    }
}
