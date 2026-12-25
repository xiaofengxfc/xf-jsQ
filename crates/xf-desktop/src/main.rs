//! 桌面端入口：默认打开图形界面；带命令行开关时按开关跑无界面链路。
//!
//! 无界面那一套（建连 → 测速选路 → 健康检查 → 断开）是排障与自检用的，
//! 命令行参数见 `--help`。
//!
//! 用法：
//!   xf-desktop [--ui] [--data-dir <目录>] [--tunnel|--system] [--global] [--no-measure]
//!   xf-desktop --headless [--run <秒>]

// 打包出来的 exe 是给双击用的：不开控制台子系统的话，每次启动都会先弹一个黑窗口。
// 调试版保留控制台，`cargo run` 与自检脚本还要读它的输出。
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod engine;
mod icon;
mod store;
mod subscriptions;
mod theme;
mod tray;
mod ui;

use engine::{AccelTarget, Engine, HealthOutcome};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use store::DataStore;
use xf_core::config::TunnelMode;

struct Options {
    data_dir: Option<PathBuf>,
    tunnel: TunnelMode,
    rule: bool,
    measure: bool,
    run_seconds: Option<u64>,
    ui: bool,
    /// 命令行里出现了"无界面"类的开关：这种情况下不要弹窗口，按参数跑完就退出。
    headless: bool,
    select: Option<String>,
    set_port: Option<u32>,
    help: bool,
    check_update: bool,
    install_update: Option<String>,
    parse_subscription: Option<String>,
    verify_refresh: bool,
    auto_update_subscriptions: bool,
    bench: bool,
    capture: Option<PathBuf>,
    /// 由「以管理员重启」拉起的实例：启动时要等上一个实例放开单实例锁。
    elevated: bool,
}

fn parse_args() -> Options {
    let mut options = Options {
        data_dir: None,
        tunnel: TunnelMode::System,
        rule: false,
        measure: true,
        run_seconds: None,
        ui: false,
        headless: false,
        select: None,
        set_port: None,
        help: false,
        check_update: false,
        install_update: None,
        parse_subscription: None,
        verify_refresh: false,
        auto_update_subscriptions: false,
        bench: false,
        capture: None,
        elevated: false,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--data-dir" => {
                if let Some(value) = args.next() {
                    options.data_dir = Some(PathBuf::from(value));
                }
            }
            "--tunnel" => {
                options.tunnel = TunnelMode::Tun;
                options.headless = true;
            }
            "--system" => {
                options.tunnel = TunnelMode::System;
                options.headless = true;
            }
            "--global" => {
                // 全局代理是现在的唯一目标：保留这个开关只为兼容既有脚本。
                options.headless = true;
            }
            "--rule" => {
                options.rule = true;
                options.headless = true;
            }
            "--no-measure" => {
                options.measure = false;
                options.headless = true;
            }
            "--ui" => options.ui = true,
            "--headless" => options.headless = true,
            "--run" => {
                options.headless = true;
                if let Some(value) = args.next() {
                    options.run_seconds = value.parse().ok();
                }
            }
            "--select" => {
                options.headless = true;
                if let Some(value) = args.next() {
                    options.select = Some(value);
                }
            }
            "--set-port" => {
                options.headless = true;
                if let Some(value) = args.next() {
                    options.set_port = value.parse().ok();
                }
            }
            "--help" | "-h" => options.help = true,
            "--check-update" => {
                options.check_update = true;
                options.headless = true;
            }
            "--install-update" => {
                options.headless = true;
                if let Some(value) = args.next() {
                    options.install_update = Some(value);
                }
            }
            "--parse-subscription" => {
                options.headless = true;
                if let Some(value) = args.next() {
                    options.parse_subscription = Some(value);
                }
            }
            "--verify-refresh" => {
                options.verify_refresh = true;
                options.headless = true;
            }
            "--auto-update-subscriptions" => {
                options.auto_update_subscriptions = true;
                options.headless = true;
            }
            "--bench" => {
                options.bench = true;
                options.headless = true;
            }
            "--capture" => {
                if let Some(value) = args.next() {
                    options.capture = Some(PathBuf::from(value));
                }
            }
            "--elevated" => options.elevated = true,
            other => eprintln!("忽略未知参数: {other}"),
        }
    }
    options
}

/// 性能基准：把旧版 `performance.test.js` 锁过的几件事用新架构重测。
///
/// 旧版那几条断言是"PowerShell 调用不超过 N 毫秒""状态接口不超过 N 毫秒"，
/// 在新架构里对应的是"网络探测""数据加载"——门槛值也要重新定义。
fn run_bench(options: &Options) {
    use std::time::Instant;

    let store = match &options.data_dir {
        Some(dir) => DataStore::at(dir.clone()),
        None => DataStore::resolve(),
    };
    println!("基准（单次耗时）");

    let started = Instant::now();
    let settings = store.load_settings();
    println!(
        "  settings.json   {:>7.2} ms",
        started.elapsed().as_secs_f64() * 1000.0
    );

    let started = Instant::now();
    let nodes = store.load_nodes();
    println!(
        "  nodes.json      {:>7.2} ms  ({} 个节点)",
        started.elapsed().as_secs_f64() * 1000.0,
        nodes.len()
    );

    println!(
        "  端口 {} / 模式 {:?}",
        settings.mixed_port(),
        settings.mode
    );
}

#[tokio::main]
async fn main() {
    // 任务栏身份：不设的话 Windows 会把窗口归到 exe 名下去，
    // 托盘图标和通知也会各自为政（旧版用 app.setAppUserModelId 做同一件事）。
    xf_win::app_identity::set_app_user_model_id("com.xiaofengxfc.xfaccelerator");
    let options = parse_args();
    if options.help {
        println!(
            "XF Accelerator {}\n\
             \n用法: xf-desktop [选项]\n\
             \n  （无参数）        打开图形界面（桌面快捷方式用的就是这个）\n\
             \n  --ui              显式打开图形界面\n\
             \n  --headless       无界面跑一遍：建连 → 测速选路 → 健康检查 → 断开\n\
             \n  --system         系统代理模式（默认）\n\
             \n  --tunnel         TUN 模式（需要管理员权限）\n\
             \n  --global         全局代理（所有流量走节点）\n\
             \n  --rule           规则代理（国内地址直连，其余走节点）\n\
             \n  --data-dir <目录> 指定用户目录（数据放在其下的 data 子目录，默认 %APPDATA%\\xf-accelerator）\n\
             \n  --run <秒>        连上后跑常驻循环若干秒（心跳与自动测速）\n\
             \n  --select <节点名> 连上后切换到指定节点\n\
             \n  --set-port <端口> 改本地代理端口并重新建连\n\
             \n  --no-measure     连上后不测速\n\
             \n  --verify-refresh 自检：测速进行中刷新订阅，确认不会互相卡死\n\
             \n  --auto-update-subscriptions 自检：按当前设置执行一次到期订阅自动更新\n\
             \n  --capture <目录>  界面自检：把五个页面各截一张图后退出（开发用）\n\
             \n  --help, -h       显示本帮助",
            env!("CARGO_PKG_VERSION")
        );
        return;
    }
    if let Some(path) = options.install_update.clone() {
        if !std::path::Path::new(&path).is_file() {
            eprintln!("安装包不存在: {path}");
            std::process::exit(2);
        }
        if xf_win::admin::open_file(&path, "") {
            println!("已启动安装程序，本进程退出");
            std::process::exit(0);
        }
        eprintln!("启动安装程序失败（可能被取消）: {path}");
        std::process::exit(1);
    }

    if options.bench {
        run_bench(&options);
        return;
    }

    if let Some(path) = options.parse_subscription.clone() {
        match std::fs::read_to_string(&path) {
            Ok(text) => match xf_core::subscription::parse_subscription(&text, &path, 0) {
                Ok(result) => {
                    println!("格式: {}", result.format.as_str());
                    println!("节点: {}", result.nodes.len());
                    for node in result.nodes.iter().take(10) {
                        println!(
                            "  {} | {} | {}:{}",
                            node.name, node.kind, node.server, node.port
                        );
                    }
                    if result.nodes.len() > 10 {
                        println!("  … 其余 {} 个", result.nodes.len() - 10);
                    }
                    if !result.errors.is_empty() {
                        println!("跳过 {} 条:", result.errors.len());
                        for item in result.errors.iter().take(5) {
                            println!("  {} — {}", item.line, item.message);
                        }
                    }
                }
                Err(error) => {
                    eprintln!("解析失败: {}", error.message);
                    std::process::exit(1);
                }
            },
            Err(error) => {
                eprintln!("读不到文件 {path}: {error}");
                std::process::exit(2);
            }
        }
        return;
    }

    if options.check_update {
        match xf_net::updates::latest_release("xiaofengxfc/xf-jsQ", None).await {
            Ok(release) => {
                let current = env!("CARGO_PKG_VERSION");
                println!("当前版本: {current}");
                println!("最新版本: {}（{}）", release.version, release.tag);
                println!(
                    "{}",
                    if xf_net::updates::is_newer(&release.version, current) {
                        "有可用更新"
                    } else {
                        "已是最新"
                    }
                );
                for asset in &release.assets {
                    println!("  产物: {} ({} KB)", asset.name, asset.size / 1024);
                }
                let items = xf_net::updates::changelog_items(&release.notes);
                if !items.is_empty() {
                    println!("更新内容:");
                    for item in items.iter().take(8) {
                        println!("  · {item}");
                    }
                }
            }
            Err(error) => eprintln!("检查更新失败: {error}"),
        }
        return;
    }
    // 双击 exe（或从快捷方式启动）要直接进界面：只有显式给了无界面开关才跑命令行那一套。
    if !options.headless || options.ui {
        run_ui(options);
        return;
    }
    run_headless(options).await;
}

fn main_window_handle(context: &eframe::CreationContext<'_>) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(handle) = context.window_handle() else {
        return 0;
    };
    match handle.as_raw() {
        RawWindowHandle::Win32(win) => win.hwnd.get(),
        _ => 0,
    }
}

fn run_ui(options: Options) {
    // 两个实例会抢同一组本地端口，表现是"连上了却打不开网页"。
    // 自检截图只是渲染，不建连，所以不受单实例限制——否则本机开着客户端就没法截图。
    let _guard = if options.capture.is_none() {
        // 提权重启由旧实例拉起，旧实例还要断开代理、关窗口才放手：这里等它一会儿。
        // 等的时间必须比旧实例的退出上限（8 秒）长，否则两边一起退出，用户什么也没看到。
        let acquired = if options.elevated {
            xf_win::single_instance::InstanceGuard::acquire_waiting(
                "Local\\XFAccelerator",
                std::time::Duration::from_secs(15),
            )
        } else {
            xf_win::single_instance::InstanceGuard::acquire("Local\\XFAccelerator")
        };
        match acquired {
            Some(guard) => Some(guard),
            None => {
                println!("XF Accelerator 已在运行，本次启动退出");
                return;
            }
        }
    } else {
        None
    };
    let store = match options.data_dir.clone() {
        Some(dir) => DataStore::at(dir),
        None => DataStore::resolve(),
    };
    // 上次退出没还原系统代理（崩溃/任务管理器结束/安装包强杀）：这里先修好，
    // 否则用户会遇到"客户端关了、所有网站打不开，重开客户端也不修"。
    match xf_win::proxy::recover_stale(store.data_dir()) {
        Ok(true) => {
            store.append_app_log("[proxy] 检测到上次未还原的系统代理，已还原");
            eprintln!("检测到上次未还原的系统代理，已还原");
        }
        Ok(false) => {}
        Err(error) => store.append_app_log(&format!("[proxy] 还原上次遗留的系统代理失败: {error}")),
    }
    // 非管理员启动时 TUN 一定连不上：老配置里存着的 TUN 偏好先落回系统代理，
    // 否则第一次点代理模式只会报权限错误，看起来像"打开不能加速"。
    let mut boot_settings = store.load_settings();
    if boot_settings.tun_enabled() && !xf_win::admin::is_elevated() {
        boot_settings.mode = "system".to_string();
        let _ = store.save_settings(&boot_settings);
    }
    let engine = Engine::new(store.clone());
    // 界面读实时量（测速进度、上下行速率）走这份共享状态，不必去抢引擎锁。
    let shared = engine.shared.clone();
    let engine = Arc::new(tokio::sync::Mutex::new(engine));
    // 托盘必须在主线程（winit 的消息循环）上创建。
    let (tray, tray_commands) = if options.capture.is_some() {
        (None, None)
    } else {
        match tray::Tray::new() {
            Some((tray, receiver)) => (Some(tray), Some(receiver)),
            None => (None, None),
        }
    };
    if options.capture.is_none() && tray.is_none() {
        eprintln!("托盘创建失败，窗口关闭将直接退出");
    }
    let runtime = tokio::runtime::Handle::current();
    // 窗口大小按主屏工作区算，并且一开始就定好：中途改尺寸会让窗口先小后大跳一下，
    // 尺寸算大了还会把右侧内容顶到屏幕外。
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_min_inner_size([880.0, 560.0])
        .with_title("XF Accelerator");
    match options.capture {
        // 自检截图要可复现：尺寸固定，不随屏幕大小变。
        Some(_) => {
            viewport = viewport.with_inner_size([1400.0, 900.0]);
        }
        None => match xf_win::screen::work_area_points() {
            Some((screen_w, screen_h)) => {
                let width = (screen_w * 0.92).clamp(880.0, 1400.0);
                let height = (screen_h * 0.9).clamp(560.0, 900.0);
                viewport = viewport.with_inner_size([width, height]).with_position([
                    ((screen_w - width) / 2.0).max(0.0),
                    ((screen_h - height) / 2.0).max(0.0),
                ]);
            }
            None => {
                viewport = viewport.with_inner_size([1180.0, 760.0]);
            }
        },
    }
    // 窗口/任务栏图标：和 exe 里那份是同一张图，任务栏上不会再出现默认的空白图标。
    if let Some(icon) = icon::window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let capture_dir = options.capture.clone();
    let ui_store = store.clone();
    let native_options = eframe::NativeOptions {
        viewport,
        // 不用 run_and_return：它在 Windows 上退出后会再跑一轮清理用的 run_on_demand，
        // 没有新消息就一直卡在 GetMessageW，托盘「退出」要等鼠标移过窗口才真正结束进程。
        run_and_return: false,
        ..Default::default()
    };
    let result = eframe::run_native(
        "XF Accelerator",
        native_options,
        Box::new(move |context| {
            // 托盘命令走独立线程：窗口收进托盘后界面帧会停，但菜单仍要能用。
            let tray_host = tray_commands.map(|receiver| {
                let host = tray::TrayHost::new(
                    engine.clone(),
                    runtime.clone(),
                    shared.clone(),
                    ui_store.clone(),
                    context.egui_ctx.clone(),
                    main_window_handle(context),
                );
                (host, receiver)
            });
            let mut app = ui::XfApp::new(
                engine,
                runtime,
                shared,
                boot_settings,
                tray,
                ui_store.clone(),
            );
            app.install_fonts(&context.egui_ctx);
            if let Some(dir) = capture_dir.clone() {
                app.start_capture(dir);
            }
            if let Some((host, receiver)) = tray_host {
                host.spawn(receiver);
            }
            Box::new(app) as Box<dyn eframe::App>
        }),
    );
    if let Err(error) = result {
        eprintln!("界面启动失败: {error}");
    }
}

async fn run_headless(options: Options) {
    let store = match options.data_dir {
        Some(dir) => DataStore::at(dir),
        None => DataStore::resolve(),
    };
    println!("数据目录: {}", store.data_dir().display());
    if !store.data_dir().is_dir() {
        eprintln!("数据目录不存在，请先用旧版客户端导入订阅");
        std::process::exit(2);
    }
    // 上次异常退出留下的系统代理备份：先还原，别让无界面连接把旧备份当成自己的。
    if let Ok(true) = xf_win::proxy::recover_stale(store.data_dir()) {
        store.append_app_log("[proxy] 检测到上次未还原的系统代理，已还原");
        println!("已还原上次遗留的系统代理");
    }

    let mut engine = Engine::new(store);
    println!(
        "节点 {} 个，模式 {}，累计时长 {}",
        engine.nodes.len(),
        if matches!(options.tunnel, TunnelMode::Tun) {
            "TUN"
        } else {
            "系统代理"
        },
        xf_core::format::format_total_duration(engine.usage().total_ms)
    );
    if engine.nodes.is_empty() {
        // 空列表有两种成因，提示不能混成一件事：真没导入订阅，和导入了但节点全被拒
        // （协议不支持、字段非法）。后者去"重新导入"是白费功夫，要看节点是怎么被拒的。
        let subscriptions = engine
            .store
            .load_subscriptions()
            .iter()
            .map(|entry| entry.nodes.len())
            .sum::<usize>();
        if subscriptions == 0 {
            eprintln!("还没有导入订阅：请先在客户端里导入订阅链接");
        } else {
            eprintln!(
                "订阅里有 {subscriptions} 个节点，但没有能被内核接受的：多为协议不受支持或字段非法，详见 app.log 里的「丢弃节点」"
            );
        }
        std::process::exit(2);
    }

    let target = if options.rule {
        AccelTarget::Rule
    } else {
        AccelTarget::Global
    };
    println!("模式: {}", target.label());
    if let Err(error) = engine.connect_scoped(options.tunnel, target).await {
        eprintln!("建连失败: {error}");
        for line in engine.logs.iter().rev().take(8).rev() {
            eprintln!("  [{}] {}", line.level, line.line);
        }
        std::process::exit(1);
    }
    println!("已连接，代理端口可用");

    if options.verify_refresh {
        let store = engine.store.clone();
        let target = store.load_subscriptions().into_iter().next();
        let Some(entry) = target else {
            eprintln!("刷新测速冲突自检: 失败（没有订阅）");
            let _ = engine.disconnect().await;
            std::process::exit(1);
        };
        // 先起一轮测速（不推进，留待常驻循环），再模拟界面点刷新：开始刷新前要先作废当前测速。
        let started = engine.start_test(engine::TestIntent::MeasureOnly).await;
        let shared = engine.shared.clone();
        shared.begin_reload();
        let refreshed = subscriptions::refresh(&store, entry.id).await;
        match refreshed {
            Ok(report) => {
                engine.reload_nodes().await;
                let expected = engine.store.load_nodes().len();
                let ok = started.is_ok()
                    && engine.test_in_progress()
                    && expected > 0
                    && engine.nodes.len() == expected
                    && !report.entry.nodes.is_empty();
                println!(
                    "刷新测速冲突自检: {}（开始测速={}，刷新后节点={}，新一轮测速={}）",
                    if ok { "通过" } else { "失败" },
                    if started.is_ok() { "是" } else { "否" },
                    engine.nodes.len(),
                    if engine.test_in_progress() {
                        "已启动"
                    } else {
                        "未启动"
                    }
                );
                if !ok {
                    let _ = engine.disconnect().await;
                    std::process::exit(1);
                }
            }
            Err(error) => {
                engine.cancel_reload().await;
                eprintln!("刷新测速冲突自检: 失败（刷新失败: {error}）");
                let _ = engine.disconnect().await;
                std::process::exit(1);
            }
        }
    }

    if options.auto_update_subscriptions {
        let store = engine.store.clone();
        let settings = store.load_settings();
        let interval = settings.subscription_update_interval_minutes();
        let outcomes = subscriptions::refresh_due(&store, engine::now_ms(), interval).await;
        if outcomes.is_empty() {
            println!("自动更新订阅自检: 没有到期的订阅");
        } else {
            let mut updated = 0usize;
            let mut changed = false;
            let mut failed = 0usize;
            for outcome in &outcomes {
                match &outcome.result {
                    Ok(report) => {
                        updated += 1;
                        if report.nodes_changed {
                            changed = true;
                        }
                    }
                    Err(error) => {
                        failed += 1;
                        eprintln!("自动更新订阅失败: {}（{error}）", outcome.name);
                    }
                }
            }
            if changed {
                engine.reload_nodes().await;
            }
            println!(
                "自动更新订阅自检: 到期 {} 条，成功 {} 条，节点变化 {}，失败 {} 条",
                outcomes.len(),
                updated,
                if changed { "是" } else { "否" },
                failed
            );
            if failed > 0 {
                let _ = engine.disconnect().await;
                std::process::exit(1);
            }
        }
    }

    if options.measure {
        match engine.measure_all().await {
            Ok(alive) => println!("测速: {alive}/{} 可用", engine.nodes.len()),
            Err(error) => eprintln!("测速失败: {error}"),
        }
        match engine.select_fastest(false, "", None).await {
            Ok(Some(name)) => {
                let avg = engine.fastest().and_then(|item| item.avg).unwrap_or(0.0);
                println!("已选线路: {name}（{avg:.0} ms）");
            }
            Ok(None) => println!("没有测通的节点"),
            Err(error) => eprintln!("选路失败: {error}"),
        }
    }

    if let Some(port) = options.set_port {
        match engine
            .update_settings(|settings| settings.mixed_port = port)
            .await
        {
            Ok(()) => println!("代理端口已改为 {port} 并重新建连"),
            Err(error) => eprintln!("改端口失败: {error}"),
        }
    }

    if let Some(name) = options.select.clone() {
        match engine.select_node(&name).await {
            Ok(()) => {
                let current = engine.selected.clone().unwrap_or_default();
                println!("已切换到: {current}");
            }
            Err(error) => eprintln!("切换失败: {error}"),
        }
    }

    match engine.health_check().await {
        HealthOutcome::Healthy => println!("健康检查: 正常"),
        HealthOutcome::Failed => println!("健康检查: 失败（继续累计）"),
        HealthOutcome::NeedsRecovery => println!("健康检查: 连续失败，需要重建连接"),
    }

    // 常驻循环：心跳、自动测速、内核自愈都走 xf_core::session 的判定。
    if let Some(seconds) = options.run_seconds {
        let mut ticks: Vec<&'static str> = Vec::new();
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(seconds) {
            let action = engine.tick(engine::now_ms()).await;
            ticks.push(action);
            if action != "idle" {
                println!(
                    "[{:>3}s] {} selected={}",
                    started.elapsed().as_secs(),
                    action,
                    engine.selected.clone().unwrap_or_else(|| "-".to_string())
                );
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        println!("常驻循环结束，共 {} 拍", ticks.len());
    }

    if let Err(error) = engine.disconnect().await {
        eprintln!("断开失败: {error}");
    }
    println!(
        "已停止代理，累计时长 {}（本次已结算）",
        xf_core::format::format_total_duration(engine.usage().total_ms)
    );
    println!("--- 日志 ---");
    for line in engine.logs.iter().rev().take(10).rev() {
        println!("  [{}] {}", line.level, line.line);
    }
}
