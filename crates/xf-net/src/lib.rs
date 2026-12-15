//! 网络层：订阅拉取与 GeoIP 数据库下载。
//!
//! 这两件事都必须"失败也不至于让加速不可用"：
//! 订阅下不下来只影响节点列表，GeoIP 下不下来只影响"国内直连分流"这一条规则。

pub mod geoip;
pub mod geosite;
pub mod subscription;
pub mod updates;

use std::time::{SystemTime, UNIX_EPOCH};

/// 当前时间的毫秒时间戳。
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}
