//! mihomo 内核编排：进程生命周期 + 本地控制接口。
//!
//! 旧版这一层（src/core.js）手里有 26 处外部命令调用，这里全部换成直调：
//! 端口占用用绑定探测、残留内核用进程快照按可执行文件路径认、停止用 TerminateProcess。

pub mod client;
pub mod core_path;
pub mod process;

pub use client::{CoreClient, CoreError};
pub use core_path::{core_dir, core_path, CORE_VERSION};
pub use process::{CoreLogLine, CoreProcess};
