//! Android 侧的绑定层：把 `xf-core` 暴露给 Kotlin。
//!
//! 桌面端直接调 `xf-core` 的函数，Android 走这里生成的 Kotlin 绑定。
//! 两端共用同一份实现——协议解析、订阅格式、测速打分、配置生成只有一处实现，不会漂移。
//!
//! 生成 Kotlin 绑定：
//!   cargo run -p xf-ffi --bin uniffi-bindgen -- generate \
//!     --library target\release\xf_ffi.dll --language kotlin --out-dir android\app\src\main\kotlin

uniffi::setup_scaffolding!();

/// 一个节点。`proxy_json` 是内核要的代理对象原文——Android 不解析它，
/// 只在写配置时原样交给 mihomo。
#[derive(Debug, Clone, uniffi::Record)]
pub struct NodeRecord {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub server: String,
    pub port: u16,
    pub proxy_json: String,
}

/// 订阅解析结果。用 `ok` 而不是 `Result`：Android 侧要的是"给用户看的错误文案"，
/// 而不是异常类型——旧版接口也是这个形状（`{ok, error, code}`）。
#[derive(Debug, Clone, uniffi::Record)]
pub struct SubscriptionOutcome {
    pub ok: bool,
    pub error: String,
    /// `uri` 或 `clash`。
    pub format: String,
    pub nodes: Vec<NodeRecord>,
    /// 被跳过的坏节点条数（保留给界面提示，不中断导入）。
    pub skipped: u32,
    /// 节点列表里的信息条目原文（剩余流量/套餐到期等），订阅列表兜底显示用。
    pub info: Vec<String>,
}

/// 订阅流量/到期信息（Android 侧转成 Kotlin 数据类展示）。
#[derive(Debug, Clone, uniffi::Record)]
pub struct QuotaRecord {
    pub upload: i64,
    pub download: i64,
    pub total: i64,
    pub expire_at: i64,
    pub info: Vec<String>,
}

/// 生成内核配置的入参。节点按 `proxy_json` 传，和订阅解析的输出格式一致。
#[derive(Debug, Clone, uniffi::Record)]
pub struct ConfigRequest {
    pub nodes_json: Vec<String>,
    /// TUN 模式（需要 VpnService 授权）。
    pub tun: bool,
    /// 是否按完整国内清单分流：规则代理传 true，全局代理传 false（只直连大流量）。
    pub split_china: bool,
    pub secret: String,
    pub mixed_port: u16,
    pub control_port: u16,
    pub dns_port: u16,
    /// VpnService 交给内核的 fd（Android 传 3；桌面端不设）。
    pub tun_fd: Option<i32>,
    /// 平台特有直连规则（Android 的 Play 平台缓存段）。
    pub extra_direct_rules: Vec<String>,
    pub tun_mtu: u32,
    /// 严格全局：全局模式下连国内大流量也交给节点。
    pub strict_global: bool,
    /// 用户自定义规则（`类型,值,目标`）。
    pub custom_rules: Vec<String>,
    /// 数据目录里有可用的 `geoip.metadb` / `geosite.dat`：有才放 GEOIP / GEOSITE 规则。
    pub geoip_available: bool,
    pub geosite_available: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct ConfigOutcome {
    pub ok: bool,
    pub error: String,
    pub yaml: String,
    /// 被内核规则拒掉的节点数（不中断，交给界面提示）。
    pub rejected: u32,
}

/// 测速打分：Android 侧把内核返回的延迟样本交给它，拿到的分值和桌面端完全一致。
#[derive(Debug, Clone, uniffi::Record)]
pub struct LatencyStat {
    pub avg: Option<u32>,
    pub jitter: Option<u32>,
    pub loss: f64,
    /// 越小越好；没有样本时是正无穷。
    pub score: f64,
}

/// 版本号：用于 Android 侧确认绑定的核心版本与安装包一致。
#[uniffi::export]
pub fn core_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

/// 解析一段订阅文本（Base64 节点列表或 Clash YAML）。
#[uniffi::export]
pub fn parse_subscription_text(content: String, source: String) -> SubscriptionOutcome {
    match xf_core::subscription::parse_subscription(&content, &source, 0) {
        Ok(parsed) => SubscriptionOutcome {
            ok: true,
            error: String::new(),
            format: parsed.format.as_str().to_string(),
            skipped: parsed.errors.len() as u32,
            info: parsed.quota.info.clone(),
            nodes: parsed
                .nodes
                .into_iter()
                .map(|node| NodeRecord {
                    id: node.id,
                    name: node.name,
                    kind: node.kind,
                    server: node.server,
                    port: node.port,
                    proxy_json: serde_json::Value::Object(node.proxy).to_string(),
                })
                .collect(),
        },
        Err(error) => SubscriptionOutcome {
            ok: false,
            error: error.message,
            format: String::new(),
            nodes: Vec::new(),
            skipped: 0,
            info: Vec::new(),
        },
    }
}

/// 解析订阅响应头 `subscription-userinfo`（upload/download/total/expire）。
#[uniffi::export]
pub fn parse_subscription_userinfo(header: String) -> QuotaRecord {
    let quota = xf_core::subscription::parse_userinfo_header(&header);
    QuotaRecord {
        upload: quota.upload.min(i64::MAX as u64) as i64,
        download: quota.download.min(i64::MAX as u64) as i64,
        total: quota.total.min(i64::MAX as u64) as i64,
        expire_at: quota.expire_at.min(i64::MAX as u64) as i64,
        info: Vec::new(),
    }
}

/// 订阅配额在列表里的展示行：与桌面端共用 `xf_core::format::quota_lines`。
#[uniffi::export]
pub fn subscription_quota_lines(
    upload: i64,
    download: i64,
    total: i64,
    expire_at: i64,
    info: Vec<String>,
) -> Vec<String> {
    let quota = xf_core::subscription::SubscriptionQuota {
        upload: upload.max(0) as u64,
        download: download.max(0) as u64,
        total: total.max(0) as u64,
        expire_at: expire_at.max(0) as u64,
        info,
    };
    xf_core::format::quota_lines(&quota)
}

/// 节点排序入参：字段与两端节点列表行一一对应。
#[derive(Debug, Clone, uniffi::Record)]
pub struct NodeOrderItem {
    pub name: String,
    pub kind: String,
    pub server: String,
    pub latency: Option<f64>,
}

/// 节点列表筛选与排序：返回原数组下标，规则与桌面端共用 `xf_core::nodes::order_nodes`。
#[uniffi::export]
pub fn order_nodes(
    query: String,
    only_available: bool,
    sort_latency: bool,
    favorites: Vec<String>,
    items: Vec<NodeOrderItem>,
) -> Vec<u32> {
    let mapped: Vec<xf_core::nodes::NodeSortItem> = items
        .into_iter()
        .map(|item| xf_core::nodes::NodeSortItem {
            name: item.name,
            kind: item.kind,
            server: item.server,
            latency: item.latency,
        })
        .collect();
    xf_core::nodes::order_nodes(&mapped, &query, only_available, sort_latency, &favorites)
        .into_iter()
        .map(|index| index as u32)
        .collect()
}

/// 代理清洗结果。`proxy_json` 是清洗后的代理对象；不合法时 `ok=false`。
#[derive(Debug, Clone, uniffi::Record)]
pub struct SanitizeOutcome {
    pub ok: bool,
    pub error: String,
    pub proxy_json: String,
}

/// 按 mihomo 的加载规则校验并清洗一条代理。
///
/// 写配置前用它过滤：一条内核不认识的代理会让整份配置校验失败，
/// 表现是"所有协议忽然都不能用"。
#[uniffi::export]
pub fn sanitize_proxy_json(proxy_json: String) -> SanitizeOutcome {
    let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(&proxy_json)
    else {
        return SanitizeOutcome {
            ok: false,
            error: "节点配置不是合法 JSON".to_string(),
            proxy_json: String::new(),
        };
    };
    match xf_core::protocols::sanitize_proxy(&map) {
        Ok(clean) => SanitizeOutcome {
            ok: true,
            error: String::new(),
            proxy_json: serde_json::Value::Object(clean).to_string(),
        },
        Err(error) => SanitizeOutcome {
            ok: false,
            error,
            proxy_json: String::new(),
        },
    }
}

/// 生成 mihomo 配置。Android 侧写 `config.yaml` 前调用。
#[uniffi::export]
pub fn build_mihomo_config(request: ConfigRequest) -> ConfigOutcome {
    let mut nodes = Vec::new();
    for raw in &request.nodes_json {
        let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(raw)
        else {
            continue;
        };
        nodes.push(xf_core::protocols::proxy_from_clash(&map, nodes.len()));
    }
    let mut settings = xf_core::config::ConfigSettings {
        mixed_port: request.mixed_port,
        control_port: request.control_port,
        dns_port: request.dns_port,
        secret: request.secret,
        split_china: request.split_china,
        strict_global: request.strict_global,
        custom_rules: request.custom_rules,
        ..Default::default()
    };
    settings.tun_mtu = if request.tun_mtu == 0 {
        xf_core::config::DEFAULT_TUN_MTU
    } else {
        request.tun_mtu
    };
    // 平台差异集中在这里：其余规则、DNS 模板、分组顺序与桌面端同源。
    settings.platform = xf_core::config::PlatformOptions {
        tun_file_descriptor: request.tun_fd,
        auto_route: request.tun_fd.is_none(),
        dns_mode: request.tun_fd.map(|_| "hijack".to_string()),
        // 内核看不到 Android 的进程表：交了 VpnService 的 fd 就把进程查找关掉。
        find_process_mode: request.tun_fd.map(|_| "off".to_string()),
        extra_direct_rules: request.extra_direct_rules,
        geoip_available: request.geoip_available,
        geosite_available: request.geosite_available,
    };
    let tunnel = if request.tun {
        xf_core::config::TunnelMode::Tun
    } else {
        xf_core::config::TunnelMode::System
    };
    match xf_core::config::build_config(&nodes, tunnel, &settings) {
        Ok(built) => match xf_core::config::render_yaml(&built.config) {
            Ok(yaml) => ConfigOutcome {
                ok: true,
                error: String::new(),
                yaml,
                rejected: built.rejected.len() as u32,
            },
            Err(error) => ConfigOutcome {
                ok: false,
                error,
                yaml: String::new(),
                rejected: 0,
            },
        },
        Err(error) => ConfigOutcome {
            ok: false,
            error,
            yaml: String::new(),
            rejected: 0,
        },
    }
}

/// 自定义规则校验结果：`rules` 是规范化后的规则（空行与注释已去掉、去重、类型与大写目标已统一）。
#[derive(Debug, Clone, uniffi::Record)]
pub struct CustomRulesOutcome {
    pub ok: bool,
    pub error: String,
    pub rules: Vec<String>,
}

/// 校验并规范一组自定义规则。第一条不合法的规则就返回错误，界面直接展示给用户。
#[uniffi::export]
pub fn normalize_custom_rules(raw: Vec<String>) -> CustomRulesOutcome {
    match xf_core::config::normalize_custom_rules(&raw) {
        Ok(rules) => CustomRulesOutcome {
            ok: true,
            error: String::new(),
            rules,
        },
        Err(error) => CustomRulesOutcome {
            ok: false,
            error,
            rules: Vec::new(),
        },
    }
}

/// 规则测试结果：按与内核配置相同的规则表离线判定一条输入。
#[derive(Debug, Clone, uniffi::Record)]
pub struct RuleTestOutcome {
    pub ok: bool,
    pub error: String,
    pub rules_count: u32,
    pub result: String,
}

/// 按当前模式与参数生成规则表，离线判定一个域名/IP 的走向。
#[uniffi::export]
pub fn test_proxy_rule(
    input: String,
    rule_mode: bool,
    strict_global: bool,
    custom_rules: Vec<String>,
    geoip_available: bool,
    geosite_available: bool,
) -> RuleTestOutcome {
    let settings = xf_core::config::ConfigSettings {
        split_china: rule_mode,
        strict_global: !rule_mode && strict_global,
        custom_rules,
        platform: xf_core::config::PlatformOptions {
            geoip_available,
            geosite_available,
            ..Default::default()
        },
        ..Default::default()
    };
    let rules = xf_core::config::build_rules(&settings);
    RuleTestOutcome {
        ok: true,
        error: String::new(),
        rules_count: rules.len() as u32,
        result: xf_core::config::explain_rule(&rules, &input),
    }
}

/// 一组延迟样本 → 综合分。规则与桌面端同源，改一处两端一起变。
#[uniffi::export]
pub fn latency_stats(values: Vec<u32>, failures: u32, samples: u32) -> LatencyStat {
    let stats = xf_core::latency::stats(&values, failures as usize, samples as usize);
    LatencyStat {
        avg: stats.avg,
        jitter: stats.jitter,
        loss: stats.loss,
        score: stats.score,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_rules_are_validated_and_normalized() {
        let raw = vec![
            "  domain-suffix , example.com , direct  ".to_string(),
            "# 注释".to_string(),
            String::new(),
        ];
        let ok = normalize_custom_rules(raw);
        assert!(ok.ok, "{}", ok.error);
        assert_eq!(ok.rules, vec!["DOMAIN-SUFFIX,example.com,DIRECT"]);

        let bad = normalize_custom_rules(vec!["MATCH,GAME".to_string()]);
        assert!(!bad.ok);
        assert!(bad.error.contains("MATCH,GAME"), "{}", bad.error);
        assert!(bad.rules.is_empty());
    }

    #[test]
    fn quota_header_and_lines_are_shared_with_desktop() {
        let record = parse_subscription_userinfo(
            "upload=100; download=300; total=1000; expire=1800000000".to_string(),
        );
        assert_eq!(record.upload, 100);
        assert_eq!(record.download, 300);
        assert_eq!(record.total, 1000);
        assert_eq!(record.expire_at, 1_800_000_000);
        let lines =
            subscription_quota_lines(record.upload, record.download, record.total, 0, Vec::new());
        assert_eq!(lines, vec!["已用 400 B / 总量 1000 B（剩余 600 B）"]);

        let parsed = parse_subscription_text(
            "proxies:\n  - name: \"剩余流量：1 GB\"\n    type: ss\n    server: 1.1.1.1\n    port: 443\n    cipher: aes-128-gcm\n    password: p\n  - name: A\n    type: ss\n    server: 2.2.2.2\n    port: 443\n    cipher: aes-128-gcm\n    password: p\n".to_string(),
            String::new(),
        );
        assert!(parsed.ok);
        assert_eq!(parsed.info, vec!["剩余流量：1 GB"]);
        assert_eq!(parsed.nodes.len(), 1);
    }

    #[test]
    fn node_order_pins_favorites_and_filters() {
        let items = vec![
            NodeOrderItem {
                name: "A".to_string(),
                kind: "ss".to_string(),
                server: "1".to_string(),
                latency: Some(80.0),
            },
            NodeOrderItem {
                name: "B".to_string(),
                kind: "vless".to_string(),
                server: "2".to_string(),
                latency: Some(30.0),
            },
            NodeOrderItem {
                name: "C".to_string(),
                kind: "ss".to_string(),
                server: "3".to_string(),
                latency: None,
            },
        ];
        let order = order_nodes(
            String::new(),
            false,
            true,
            vec!["A".to_string()],
            items.clone(),
        );
        assert_eq!(order, vec![0, 1, 2]);
        let available = order_nodes(String::new(), true, false, Vec::new(), items);
        assert_eq!(available, vec![0, 1]);
    }

    #[test]
    fn rule_test_follows_mode_and_custom_rules() {
        let rule = test_proxy_rule(
            "www.example.cn".to_string(),
            true,
            false,
            Vec::new(),
            false,
            false,
        );
        assert!(rule.ok);
        assert!(rule.rules_count > 10);
        assert!(rule.result.contains("DOMAIN-SUFFIX,cn,DIRECT"));

        let custom = test_proxy_rule(
            "intranet.test".to_string(),
            false,
            false,
            vec!["DOMAIN,intranet.test,DIRECT".to_string()],
            false,
            false,
        );
        assert!(custom.result.contains("DOMAIN,intranet.test,DIRECT"));
        assert!(custom.result.contains("直连"));

        let strict = test_proxy_rule(
            "www.bilibili.com".to_string(),
            false,
            true,
            Vec::new(),
            false,
            false,
        );
        assert!(strict.result.contains("MATCH,GAME"), "{}", strict.result);
    }
}
