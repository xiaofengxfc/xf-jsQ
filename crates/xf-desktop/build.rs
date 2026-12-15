//! 把图标与版本信息写进 Windows 可执行文件的资源段。
//!
//! 没有这一段，exe 在资源管理器、快捷方式和任务栏里就是一张空白（系统默认）图标；
//! 属性页里连"产品名称/版本"都读不到。资源只在 Windows 目标上编译，
//! 交叉编译 Android 的 xf-ffi 时 build.rs 也要能跑通，所以先看目标平台再动手。

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../build/icon.ico");
    println!("cargo:rerun-if-changed=../../build/icon-192.png");

    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }

    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let icon = manifest_dir.join("../../build/icon.ico");
    if !icon.is_file() {
        panic!("缺少 build/icon.ico，exe 会没有图标：{}", icon.display());
    }

    let mut res = winres::WindowsResource::new();
    res.set_icon(&icon.to_string_lossy());
    // 这些字段就是"属性 → 详细信息"里看到的内容，用户核对版本时看的是它们。
    res.set("ProductName", "XF Accelerator")
        .set("FileDescription", "XF Accelerator")
        .set("CompanyName", "xiaofengxfc")
        .set("LegalCopyright", "Copyright © 2026 xiaofengxfc")
        .set("OriginalFilename", "xf-desktop.exe")
        .set("InternalName", "xf-desktop");
    if let Err(error) = res.compile() {
        panic!("编译 Windows 资源失败（需要 Windows SDK 的 rc.exe）：{error}");
    }
}
