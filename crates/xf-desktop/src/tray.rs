//! 系统托盘：关窗口不退出、后台继续加速。
//!
//! 旧版靠 Electron 的 `Tray`；这里用 `tray-icon`。
//! Windows 上托盘要求创建它的线程有消息循环——eframe 的主线程就是 winit 的消息循环，
//! 所以在 `run_native` 之前于主线程创建即可。

use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

/// 托盘菜单里可以被点到的动作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayCommand {
    Show,
    Disconnect,
    Elevate,
    Quit,
}

pub struct Tray {
    _icon: TrayIcon,
    show_item: MenuItem,
    disconnect_item: MenuItem,
    quit_item: MenuItem,
    elevate_item: MenuItem,
    connected: bool,
}

/// 托盘图标：优先用产物里的 `public/icon-192.png`，解不出来再退回纯色占位。
///
/// 只引 `png` 解码器（几百 KB），不为了一个图标把整个 `image` 依赖拉进来。
fn load_icon() -> Icon {
    if let Some(icon) = load_icon_from_png() {
        return icon;
    }
    placeholder_icon()
}

fn icon_candidates() -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        let mut dir = exe.parent().map(std::path::Path::to_path_buf);
        while let Some(current) = dir {
            out.push(current.join("public").join("icon-192.png"));
            out.push(
                current
                    .join("resources")
                    .join("public")
                    .join("icon-192.png"),
            );
            dir = current.parent().map(std::path::Path::to_path_buf);
        }
    }
    out
}

fn load_icon_from_png() -> Option<Icon> {
    for path in icon_candidates() {
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let Ok(decoder) = png::Decoder::new(std::io::Cursor::new(bytes)).read_info() else {
            continue;
        };
        let info = decoder.info();
        let (width, height) = (info.width, info.height);
        let mut reader = decoder;
        let mut buffer = vec![0_u8; reader.output_buffer_size().unwrap_or(0)];
        if reader.next_frame(&mut buffer).is_err() {
            continue;
        }
        // 托盘点位很小，按最近邻缩到 32×32 就够，避免为一次缩放引入额外依赖。
        let target = 32_u32;
        let mut rgba = Vec::with_capacity((target * target * 4) as usize);
        for y in 0..target {
            for x in 0..target {
                let sx = (x * width / target).min(width.saturating_sub(1));
                let sy = (y * height / target).min(height.saturating_sub(1));
                let offset = ((sy * width + sx) * 4) as usize;
                if offset + 4 <= buffer.len() {
                    rgba.extend_from_slice(&buffer[offset..offset + 4]);
                } else {
                    rgba.extend_from_slice(&[0x25, 0x63, 0xeb, 0xff]);
                }
            }
        }
        if let Ok(icon) = Icon::from_rgba(rgba, target, target) {
            return Some(icon);
        }
    }
    None
}

fn placeholder_icon() -> Icon {
    const SIZE: u32 = 16;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for _ in 0..SIZE * SIZE {
        rgba.extend_from_slice(&[0x25, 0x63, 0xeb, 0xff]);
    }
    Icon::from_rgba(rgba, SIZE, SIZE).expect("图标数据应合法")
}

/// 托盘菜单的可测模型：文案与启用态由它决定，UI 只负责套壳。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayModel {
    pub tooltip: String,
    pub disconnect_enabled: bool,
    /// 已经是管理员时不必再提供「以管理员重启」。
    pub elevate_enabled: bool,
}

/// 按连接状态与当前线路算出托盘要显示什么。
///
/// 文案里带上节点名是刻意的：用户把窗口收进托盘后，唯一能看到"现在走哪条线"的地方
/// 就是这里。旧版也是这个做法（`trayLabel`）。
pub fn tray_model(connected: bool, node: Option<&str>, elevated: bool) -> TrayModel {
    let tooltip = match (connected, node) {
        (true, Some(name)) if !name.is_empty() => format!("XF Accelerator · 加速中 · {name}"),
        (true, _) => "XF Accelerator · 加速中".to_string(),
        (false, _) => "XF Accelerator · 未加速".to_string(),
    };
    TrayModel {
        tooltip,
        disconnect_enabled: connected,
        elevate_enabled: !elevated,
    }
}

impl Tray {
    pub fn new() -> Option<Self> {
        let menu = Menu::new();
        let show_item = MenuItem::new("显示窗口", true, None);
        let disconnect_item = MenuItem::new("断开加速", false, None);
        let quit_item = MenuItem::new("退出", true, None);
        let elevate_item = MenuItem::new("以管理员重启（TUN 需要）", true, None);
        menu.append(&show_item).ok()?;
        menu.append(&disconnect_item).ok()?;
        menu.append(&elevate_item).ok()?;
        menu.append(&quit_item).ok()?;
        let icon = TrayIconBuilder::new()
            .with_tooltip("XF Accelerator")
            .with_menu(Box::new(menu))
            .with_icon(load_icon())
            .build()
            .ok()?;
        Some(Self {
            _icon: icon,
            show_item,
            disconnect_item,
            quit_item,
            elevate_item,
            connected: false,
        })
    }

    /// 按连接状态启用/禁用「断开加速」，并更新提示文案。
    pub fn sync(&mut self, connected: bool, node: Option<&str>) {
        if self.connected == connected {
            return;
        }
        self.connected = connected;
        let model = tray_model(connected, node, xf_win::admin::is_elevated());
        self.disconnect_item.set_enabled(model.disconnect_enabled);
        self.elevate_item.set_enabled(model.elevate_enabled);
        self._icon.set_tooltip(Some(&model.tooltip)).ok();
    }

    /// 取一次菜单点击（没有就返回 None）。每帧调一次即可。
    pub fn poll(&self) -> Option<TrayCommand> {
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            if event.id == self.show_item.id() {
                return Some(TrayCommand::Show);
            }
            if event.id == self.disconnect_item.id() {
                return Some(TrayCommand::Disconnect);
            }
            if event.id == self.quit_item.id() {
                return Some(TrayCommand::Quit);
            }
            if event.id == self.elevate_item.id() {
                return Some(TrayCommand::Elevate);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::tray_model;

    #[test]
    fn tooltip_names_the_current_line() {
        // 窗口收进托盘后，用户唯一能看到"走哪条线"的地方就是提示文案。
        let model = tray_model(true, Some("日本东京 02"), false);
        assert_eq!(model.tooltip, "XF Accelerator · 加速中 · 日本东京 02");
        assert!(model.disconnect_enabled);
    }

    #[test]
    fn idle_state_disables_disconnect() {
        let model = tray_model(false, None, false);
        assert_eq!(model.tooltip, "XF Accelerator · 未加速");
        assert!(!model.disconnect_enabled, "没连接时断开菜单应置灰");
    }

    #[test]
    fn elevate_is_hidden_when_already_admin() {
        let admin = tray_model(false, None, true);
        assert!(!admin.elevate_enabled, "已经是管理员就不该再提示提权");
        let normal = tray_model(false, None, false);
        assert!(normal.elevate_enabled);
    }

    #[test]
    fn connected_without_a_node_still_shows_accelerating() {
        let model = tray_model(true, Some(""), false);
        assert_eq!(model.tooltip, "XF Accelerator · 加速中");
    }
}
