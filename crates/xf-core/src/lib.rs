//! XF Accelerator 的平台无关核心。
//!
//! 桌面端（egui）与 Android 端（Kotlin + UniFFI）共用这一层：
//! 这里不允许出现任何平台 API，也不允许 unsafe。

#![forbid(unsafe_code)]

pub mod catalog;
pub mod config;
pub mod latency;
pub mod logging;
pub mod protocols;
pub mod regions;
mod regions_data;
pub mod session;
pub mod settings;
pub mod subscription;
pub mod usage;
