//! 系统托盘：关窗口不退出、后台继续加速。
//!
//! 旧版靠 Electron 的 `Tray`；这里用 `tray-icon`。
//! Windows 上托盘要求创建它的线程有消息循环——eframe 的主线程就是 winit 的消息循环，
//! 所以在 `run_native` 之前于主线程创建即可。

use crate::engine::{Engine, SharedStatus};
use crate::store::DataStore;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::Duration;
use tokio::runtime::Handle;
use tokio::sync::Mutex;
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
    disconnect_item: MenuItem,
    elevate_item: MenuItem,
    connected: bool,
    /// 上次写进托盘提示的文案：线路名变化时也要刷新。
    tooltip: String,
}

/// 托盘图标：用编进 exe 的那份图（见 `crate::icon`），解不出来再退回纯色占位。
fn load_icon() -> Icon {
    crate::icon::tray_icon().unwrap_or_else(placeholder_icon)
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
        (true, Some(name)) if !name.is_empty() => format!("XF Accelerator · 代理中 · {name}"),
        (true, _) => "XF Accelerator · 代理中".to_string(),
        (false, _) => "XF Accelerator · 未代理".to_string(),
    };
    TrayModel {
        tooltip,
        disconnect_enabled: connected,
        elevate_enabled: !elevated,
    }
}

impl Tray {
    /// 创建托盘菜单，并启动独立的菜单事件监听线程。
    ///
    /// 菜单事件必须脱离界面帧处理：窗口收进托盘后 winit 收不到重绘事件，
    /// `XfApp::update` 不再运行，以前在 update 里 `try_recv` 的做法会让
    /// 「显示窗口 / 停止代理 / 退出」全部没有反应。
    pub fn new() -> Option<(Self, Receiver<TrayCommand>)> {
        let menu = Menu::new();
        let show_item = MenuItem::new("显示窗口", true, None);
        let disconnect_item = MenuItem::new("停止代理", false, None);
        let quit_item = MenuItem::new("退出", true, None);
        let elevate_item = MenuItem::new("以管理员重启（TUN 需要）", true, None);
        menu.append(&show_item).ok()?;
        menu.append(&disconnect_item).ok()?;
        menu.append(&elevate_item).ok()?;
        menu.append(&quit_item).ok()?;
        let (sender, receiver) = mpsc::channel();
        let show_id = show_item.id().clone();
        let disconnect_id = disconnect_item.id().clone();
        let quit_id = quit_item.id().clone();
        let elevate_id = elevate_item.id().clone();
        std::thread::Builder::new()
            .name("tray-menu-events".into())
            .spawn(move || {
                while let Ok(event) = MenuEvent::receiver().recv() {
                    let command = if event.id == show_id {
                        TrayCommand::Show
                    } else if event.id == disconnect_id {
                        TrayCommand::Disconnect
                    } else if event.id == quit_id {
                        TrayCommand::Quit
                    } else if event.id == elevate_id {
                        TrayCommand::Elevate
                    } else {
                        continue;
                    };
                    if sender.send(command).is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        let icon = TrayIconBuilder::new()
            .with_tooltip("XF Accelerator")
            .with_menu(Box::new(menu))
            .with_icon(load_icon())
            .build()
            .ok()?;
        Some((
            Self {
                _icon: icon,
                disconnect_item,
                elevate_item,
                connected: false,
                tooltip: String::new(),
            },
            receiver,
        ))
    }

    /// 按连接状态启用/禁用「停止代理」，并更新提示文案。
    pub fn sync(&mut self, connected: bool, node: Option<&str>) {
        let model = tray_model(connected, node, xf_win::admin::is_elevated());
        // 线路名变了也要刷：窗口收进托盘后，提示文案是用户唯一能看到"现在走哪条线"的地方。
        if self.connected == connected && self.tooltip == model.tooltip {
            return;
        }
        self.connected = connected;
        self.tooltip = model.tooltip.clone();
        self.disconnect_item.set_enabled(model.disconnect_enabled);
        self.elevate_item.set_enabled(model.elevate_enabled);
        self._icon.set_tooltip(Some(&model.tooltip)).ok();
    }
}

/// 托盘命令的执行环境：不依赖界面帧，窗口隐藏时同样生效。
pub struct TrayHost {
    engine: Arc<Mutex<Engine>>,
    runtime: Handle,
    shared: Arc<SharedStatus>,
    store: DataStore,
    ctx: eframe::egui::Context,
    hwnd: isize,
    main_thread_id: u32,
    shutting_down: Arc<AtomicBool>,
}

const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(8);
const FORCE_EXIT_AFTER: Duration = Duration::from_secs(3);

/// 托盘直接调用 Win32 显示窗口后，需要让界面补发一次 Visible(true)，
/// 把 winit 内部的可见状态同步回来；否则之后点 × 时 winit 会以为窗口本来就是隐藏的，
/// 不再真正隐藏窗口（收进托盘失效）。
static SHOW_SYNC: AtomicBool = AtomicBool::new(false);

pub fn take_show_sync() -> bool {
    SHOW_SYNC.swap(false, Ordering::SeqCst)
}

impl TrayHost {
    pub fn new(
        engine: Arc<Mutex<Engine>>,
        runtime: Handle,
        shared: Arc<SharedStatus>,
        store: DataStore,
        ctx: eframe::egui::Context,
        hwnd: isize,
    ) -> Self {
        Self {
            engine,
            runtime,
            shared,
            store,
            ctx,
            hwnd,
            main_thread_id: xf_win::window::current_thread_id(),
            shutting_down: Arc::new(AtomicBool::new(false)),
        }
    }

    /// 启动命令处理线程：菜单事件到来时直接执行，等界面下一帧不再可靠。
    pub fn spawn(self, receiver: Receiver<TrayCommand>) {
        let _ = std::thread::Builder::new()
            .name("tray-commands".into())
            .spawn(move || {
                for command in receiver {
                    self.handle(command);
                }
            });
    }

    fn handle(&self, command: TrayCommand) {
        if self.shutting_down.load(Ordering::SeqCst) {
            return;
        }
        match command {
            TrayCommand::Show => {
                xf_win::window::show_main_window(self.hwnd);
                SHOW_SYNC.store(true, Ordering::SeqCst);
                self.ctx.request_repaint();
            }
            TrayCommand::Disconnect => {
                self.shared.cancel_test();
                let engine = self.engine.clone();
                let ctx = self.ctx.clone();
                self.runtime.spawn(async move {
                    let mut guard = engine.lock().await;
                    let _ = guard.disconnect().await;
                    ctx.request_repaint();
                });
            }
            TrayCommand::Elevate => self.shutdown(true),
            TrayCommand::Quit => self.shutdown(false),
        }
    }

    fn shutdown(&self, elevate: bool) {
        if self.shutting_down.swap(true, Ordering::SeqCst) {
            return;
        }
        // 退出时同样先打断后台测速：否则断开任务排不到锁，系统代理和内核都留在原地。
        self.shared.cancel_test();
        let engine = self.engine.clone();
        let store = self.store.clone();
        let ctx = self.ctx.clone();
        let hwnd = self.hwnd;
        let main_thread_id = self.main_thread_id;
        let shutting_down = self.shutting_down.clone();
        self.runtime.spawn(async move {
            let disconnected = tokio::time::timeout(SHUTDOWN_TIMEOUT, async {
                let mut guard = engine.lock().await;
                guard.disconnect().await
            })
            .await;
            if disconnected.is_err() {
                // 内核/锁卡住时兜底还原系统代理，别留一个指向空端口的代理。
                let _ = xf_win::proxy::restore(store.data_dir());
            }
            if elevate {
                let launched = std::env::current_exe()
                    .map(|exe| {
                        let path = exe.to_string_lossy().to_string();
                        xf_win::admin::restart_elevated(&path, "--elevated")
                    })
                    .unwrap_or(false);
                if !launched {
                    // 提权被取消时不能把当前实例退掉，托盘菜单继续可用。
                    shutting_down.store(false, Ordering::SeqCst);
                    xf_win::window::show_main_window(hwnd);
                    SHOW_SYNC.store(true, Ordering::SeqCst);
                    crate::ui::notify_call("提权被取消，继续使用当前实例", true);
                    ctx.request_repaint();
                    return;
                }
            }
            // 叫醒主线程消息循环，让它正常退出并释放托盘图标与窗口资源。
            xf_win::window::exit_message_loop(main_thread_id);
            // 万一线程没能在时限内退出，强制结束，保证进程真的没了。
            std::thread::spawn(|| {
                std::thread::sleep(FORCE_EXIT_AFTER);
                std::process::exit(0);
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::tray_model;

    #[test]
    fn tooltip_names_the_current_line() {
        // 窗口收进托盘后，用户唯一能看到"走哪条线"的地方就是提示文案。
        let model = tray_model(true, Some("日本东京 02"), false);
        assert_eq!(model.tooltip, "XF Accelerator · 代理中 · 日本东京 02");
        assert!(model.disconnect_enabled);
    }

    #[test]
    fn idle_state_disables_disconnect() {
        let model = tray_model(false, None, false);
        assert_eq!(model.tooltip, "XF Accelerator · 未代理");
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
        assert_eq!(model.tooltip, "XF Accelerator · 代理中");
    }
}
