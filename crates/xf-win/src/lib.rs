//! Windows 平台层：把旧版用 PowerShell 拼出来的系统操作换成直调 Win32。
//!
//! 旧版这些能力全靠外部命令：`Get-Process` 取进程表、`Get-NetTCPConnection` 查端口、
//! `reg add` 改系统代理、`Get-CimInstance` 杀残留内核。每次调用几百毫秒，还会被
//! 组策略、编码、PowerShell 版本挡住。这里是同一批能力的直接实现。

#![cfg(windows)]

pub mod admin;
pub mod app_identity;
pub mod local_games;
pub mod network;
pub mod network_ffi;
pub mod ports;
pub mod processes;
pub mod proxy;
pub mod registry;
pub mod screen;
pub mod single_instance;
pub mod steam;
