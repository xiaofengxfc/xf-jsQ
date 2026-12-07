//! Android 侧的绑定层：把 `xf-core` 暴露给 Kotlin。
//!
//! 桌面端直接调 `xf-core` 的函数，Android 走这里生成的 Kotlin 绑定。
//! 两端共用同一份实现——这正是"全量重写"最实在的收益：区服表、协议解析、
//! 订阅格式、测速打分只有一处实现，不会漂移。
//!
//! 生成 Kotlin 绑定：
//!   cargo run -p xf-ffi --bin uniffi-bindgen -- generate \
//!     --library target\release\xf_ffi.dll --language kotlin --out-dir android\app\src\main\kotlin

uniffi::setup_scaffolding!();

/// 一个区服条目。刻意在边界上重新声明，而不是直接把 `xf_core` 的类型标成 uniffi 类型——
/// 核心库不该被绑定层的宏污染，Android 端也不该看见桌面端才用的字段。
#[derive(Debug, Clone, uniffi::Record)]
pub struct RegionRecord {
    pub id: String,
    pub name: String,
    pub target: String,
    pub domains: Vec<String>,
}

/// 区服方案：`node` 只用区内节点、`fallback` 借用现有节点、`direct` 直连。
#[derive(Debug, Clone, uniffi::Record)]
pub struct RegionPlanRecord {
    pub mode: String,
    pub candidates: Vec<String>,
    pub targets: Vec<String>,
}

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
}

/// 生成内核配置的入参。节点按 `proxy_json` 传，和订阅解析的输出格式一致。
#[derive(Debug, Clone, uniffi::Record)]
pub struct ConfigRequest {
    pub nodes_json: Vec<String>,
    /// TUN 模式（需要 VpnService 授权）。
    pub tun: bool,
    /// 全局代理，而不是只加速选中的游戏。
    pub global: bool,
    /// 国内直连（GEOIP,CN,DIRECT + 平台下载规则）。
    ///
    /// Android 旧版配置里没有这一段：手机端的出口是 tun2socks + 本地代理，
    /// 加直连会让部分游戏流量绕过加速，和原来的行为不一致。
    pub split_china: bool,
    pub secret: String,
    pub mixed_port: u16,
    pub control_port: u16,
    pub dns_port: u16,
    /// VpnService 交给内核的 fd（Android 传 3；桌面端不设）。
    pub tun_fd: Option<i32>,
    /// Android 不支持按进程分流：整机走 GAME。
    pub per_process_rules: bool,
    /// 平台特有直连规则（Android 的 Play 平台缓存段）。
    pub extra_direct_rules: Vec<String>,
    pub tun_mtu: u32,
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

/// 节点区域识别：Android 侧给节点打标用，和桌面端同一套规则。
#[uniffi::export]
pub fn node_region(name: String) -> String {
    xf_core::regions::node_region(&name)
}

/// 一款游戏可选的区服。`game_id` 在区服表里查不到就返回空列表，
/// Android 侧据此决定"不显示区服选择器"。
#[uniffi::export]
pub fn game_regions(game_id: String) -> Vec<RegionRecord> {
    xf_core::regions::game_regions_for(&game_id, None)
        .into_iter()
        .map(|region| RegionRecord {
            id: region.id,
            name: region.name,
            target: region.target,
            domains: region.domains,
        })
        .collect()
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
        },
    }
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

/// 区域代码 → 中文名（hk → 香港）。认不出返回空串。
#[uniffi::export]
pub fn region_label(code: String) -> String {
    xf_core::regions::node_region_label(&code)
}

/// 区服 → 可接受的节点区域，按优先级排列。空列表表示不限制出口（`auto`）。
#[uniffi::export]
pub fn region_targets(target: String) -> Vec<String> {
    xf_core::regions::region_targets(&target)
        .into_iter()
        .map(str::to_string)
        .collect()
}

/// 节点是否属于当前区服；没有区服约束时一律算匹配。
///
/// `node_region` 传空串时按节点名现场识别——Android 侧不需要自己缓存区域。
#[uniffi::export]
pub fn node_in_region(node_region: String, node_name: String, target: String) -> bool {
    let region = xf_core::regions::Region {
        id: target.clone(),
        name: String::new(),
        target,
        domains: Vec::new(),
    };
    let explicit = if node_region.is_empty() {
        None
    } else {
        Some(node_region.as_str())
    };
    xf_core::regions::node_in_region(&region, explicit, &node_name)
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
        global_proxy: request.global,
        split_china: request.split_china,
        ..Default::default()
    };
    settings.region_nodes = Vec::new();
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
        find_process_mode: if request.per_process_rules {
            None
        } else {
            Some("off".to_string())
        },
        extra_direct_rules: request.extra_direct_rules,
        per_process_rules: request.per_process_rules,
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

/// 按区服规划线路：Android 侧点「加速」前调用它，决定用区内节点、借用现有节点还是直连。
#[uniffi::export]
pub fn plan_for_region(target: Option<String>, node_names: Vec<String>) -> RegionPlanRecord {
    let region = target.map(|target| xf_core::regions::Region {
        id: target.clone(),
        name: String::new(),
        target,
        domains: Vec::new(),
    });
    let names: Vec<&str> = node_names.iter().map(String::as_str).collect();
    let plan = xf_core::regions::region_plan(region.as_ref(), &names);
    RegionPlanRecord {
        mode: plan.mode.as_str().to_string(),
        candidates: plan.candidates,
        targets: plan.targets,
    }
}
