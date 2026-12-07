//! 游戏库与状态展示的纯逻辑。
//!
//! 旧版 shared/game-library.js 里有一半是给 WebView 拼 HTML 字符串的（`railItemHtml`、
//! `pickListHtml` 之类）。桌面端换 egui、手机端换 Compose 之后那部分整体作废，
//! 这里保留的是它们背后真正的判定：筛选、分类排序、选中回退、加速范围、
//! 节点排序优先级，以及界面上那些固定文案与数字格式。
//!
//! 注意：拼 HTML 的那套函数**没有**搬过来，所以 `escapeHtml` 也不需要了；
//! 原生控件的文本不需要转义。

use crate::regions::{node_in_region, Region};
use serde::{Deserialize, Serialize};

pub const ALL_CATEGORIES: &str = "全部";
/// 伪分类：只在「已安装」里挑游戏，几百款清单的默认视图靠它保持「我的游戏」的熟悉感。
pub const INSTALLED_CATEGORY: &str = "已安装";

// ---------------------------------------------------------------- 游戏清单

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Game {
    pub id: String,
    pub name: String,
    pub short: String,
    pub category: String,
    pub tone: String,
    pub platforms: Vec<String>,
    pub aliases: Vec<String>,
    pub icon: String,
    pub steam: bool,
    pub steam_app_id: Option<u64>,
    pub steam_folders: Vec<String>,
    pub exe_names: Vec<String>,
    pub processes: Vec<String>,
    pub domains: Vec<String>,
    pub path_hints: Vec<String>,
    pub cover_url: String,
    pub packages: Vec<String>,
    /// 运行时由扫描结果填充，不在清单文件里。
    pub installed: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Catalog {
    pub version: u32,
    pub pc: Vec<Game>,
    pub android: Vec<Game>,
}

impl Catalog {
    pub fn parse(text: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|error| format!("游戏清单解析失败: {error}"))
    }

    pub fn pc_len(&self) -> usize {
        self.pc.len()
    }

    pub fn android_len(&self) -> usize {
        self.android.len()
    }
}

// ---------------------------------------------------------------- 筛选与选择

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameCounts {
    pub installed: usize,
    pub total: usize,
}

pub fn library_counts(games: &[Game]) -> GameCounts {
    GameCounts {
        installed: games.iter().filter(|game| game.installed).count(),
        total: games.len(),
    }
}

/// 分类列表：`全部` / `已安装` 在前，其余按数量倒序排。
///
/// 数量多的分类排前面：几百款游戏时用户找的是 FPS/射击这些大类。
/// 同数量时旧版用 `localeCompare("zh-CN")`（拼音序），这里退化成字典序——
/// 只影响同数量中文分类之间的先后，不影响筛选结果。
pub fn categories_of(games: &[Game], installed_only: bool) -> Vec<String> {
    let list: Vec<&Game> = games
        .iter()
        .filter(|game| !installed_only || game.installed)
        .collect();
    let mut counts: Vec<(String, usize)> = Vec::new();
    for game in &list {
        let category = if game.category.is_empty() {
            "其他".to_string()
        } else {
            game.category.clone()
        };
        match counts.iter_mut().find(|(name, _)| *name == category) {
            Some((_, count)) => *count += 1,
            None => counts.push((category, 1)),
        }
    }
    counts.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));
    let mut out = vec![ALL_CATEGORIES.to_string()];
    if !installed_only {
        out.push(INSTALLED_CATEGORY.to_string());
    }
    out.extend(counts.into_iter().map(|(name, _)| name));
    out
}

/// 筛选：默认只出已安装的游戏；`已安装` 是伪分类；关键词连别名一起匹配。
pub fn filter_games<'a>(
    games: &'a [Game],
    query: &str,
    category: &str,
    installed_only: bool,
) -> Vec<&'a Game> {
    let keyword = query.trim().to_lowercase();
    games
        .iter()
        .filter(|game| {
            if installed_only && !game.installed {
                return false;
            }
            if category == INSTALLED_CATEGORY {
                if !game.installed {
                    return false;
                }
            } else if !category.is_empty()
                && category != ALL_CATEGORIES
                && game.category != category
            {
                return false;
            }
            if keyword.is_empty() {
                return true;
            }
            // 别名也参与搜索：Steam 英文名、缩写（LOL/CF）都能搜到。
            let mut haystack = vec![
                game.name.as_str(),
                game.category.as_str(),
                game.short.as_str(),
            ];
            haystack.extend(game.aliases.iter().map(String::as_str));
            haystack
                .iter()
                .filter(|part| !part.is_empty())
                .map(|part| part.to_lowercase())
                .collect::<Vec<_>>()
                .join(" ")
                .contains(&keyword)
        })
        .collect()
}

/// 本地记住的选择如果失效（卸载/换机），回退到第一个已安装的游戏。
pub fn select_game(games: &[Game], stored_id: &str) -> String {
    if let Some(remembered) = games
        .iter()
        .find(|game| game.id == stored_id && game.installed)
    {
        return remembered.id.clone();
    }
    if let Some(first_installed) = games.iter().find(|game| game.installed) {
        return first_installed.id.clone();
    }
    games
        .first()
        .map(|game| game.id.clone())
        .unwrap_or_default()
}

pub fn game_by_id<'a>(games: &'a [Game], id: &str) -> Option<&'a Game> {
    games.iter().find(|game| game.id == id)
}

// ---------------------------------------------------------------- 加速范围

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Idle,
    Global,
    Game,
}

impl Scope {
    pub fn as_str(self) -> &'static str {
        match self {
            Scope::Idle => "idle",
            Scope::Global => "global",
            Scope::Game => "game",
        }
    }
}

/// 两端状态字段的并集：电脑端用 `global_proxy` + `active_game_id`，
/// 手机端用 `scope` + `game_packages`，这里统一判定。
#[derive(Debug, Clone, Default)]
pub struct AccelStatus<'a> {
    pub connected: bool,
    pub scope: Option<&'a str>,
    pub global_proxy: bool,
    pub active_game_id: Option<&'a str>,
    pub game_packages: &'a [String],
}

/// 范围由入口决定：游戏页点加速只加速那一个游戏，代理页点是全局。
pub fn accelerate_scope(status: &AccelStatus<'_>) -> Scope {
    if !status.connected {
        return Scope::Idle;
    }
    match status.scope {
        Some("game") => return Scope::Game,
        Some("global") => return Scope::Global,
        _ => {}
    }
    if status.global_proxy {
        return Scope::Global;
    }
    if status.active_game_id.is_some() {
        Scope::Game
    } else {
        Scope::Global
    }
}

/// 当前正在按游戏加速的游戏 id；全局代理时一律返回 `None`。
pub fn accelerating_game_id<'a>(status: &'a AccelStatus<'a>) -> Option<&'a str> {
    if accelerate_scope(status) != Scope::Game {
        return None;
    }
    if let Some(id) = status.active_game_id {
        return Some(id);
    }
    match status.game_packages {
        [only] => Some(only.as_str()),
        _ => None,
    }
}

pub fn is_accelerating(status: &AccelStatus<'_>, game_id: &str) -> bool {
    !game_id.is_empty() && accelerating_game_id(status) == Some(game_id)
}

pub fn global_connected(status: &AccelStatus<'_>) -> bool {
    accelerate_scope(status) == Scope::Global
}

/// 「开始游戏」是否要先建连：已经加速时（游戏或全局都算）只启动游戏，
/// 不改变当前加速范围。
pub fn needs_accelerate_before_launch(connected: Option<bool>) -> bool {
    !connected.unwrap_or(false)
}

// ---------------------------------------------------------------- 节点列表

#[derive(Debug, Clone, PartialEq, Default)]
pub struct NodeView {
    pub name: String,
    pub kind: String,
    pub server: String,
    pub region: Option<String>,
    pub avg: Option<f64>,
    pub tested: bool,
}

/// 节点列表签名：用来判断列表是否变化，避免每轮刷新都重建界面。
pub fn node_signature(nodes: &[NodeView]) -> String {
    nodes
        .iter()
        .map(|node| node.name.as_str())
        .collect::<Vec<_>>()
        .join("\u{1}")
}

pub fn best_node(nodes: &[NodeView]) -> Option<&NodeView> {
    nodes
        .iter()
        .filter(|node| node.avg.is_some())
        .min_by(|left, right| {
            left.avg
                .unwrap_or(f64::INFINITY)
                .partial_cmp(&right.avg.unwrap_or(f64::INFINITY))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
}

pub fn current_node<'a>(nodes: &'a [NodeView], selected: Option<&str>) -> Option<&'a NodeView> {
    match selected {
        Some(name) if !name.is_empty() => nodes.iter().find(|node| node.name == name),
        _ => best_node(nodes),
    }
}

/// 出口节点显示名：锁定/自动选中的节点名 → 实测最低延迟的节点 → 都没有才是「自动选择」。
///
/// 自动选择模式下也必须显示真实线路，否则用户只看到「自动选择」四个字。
pub fn exit_node_name(nodes: &[NodeView], selected: Option<&str>) -> String {
    if let Some(node) = current_node(nodes, selected) {
        if !node.name.is_empty() {
            return node.name.clone();
        }
    }
    if let Some(name) = selected.filter(|name| !name.is_empty()) {
        return name.to_string();
    }
    "自动选择".to_string()
}

pub fn is_auto_mode(auto_select: bool, pinned: bool) -> bool {
    auto_select && !pinned
}

/// 节点选择列表的顺序：区内优先 → 有延迟的优先 → 延迟升序 → 测过但不可用的排最后。
///
/// 返回入参下标，调用方按序渲染即可；同级保持原顺序（稳定排序）。
pub fn picker_order(nodes: &[NodeView], region: Option<&Region>) -> Vec<usize> {
    let mut ranked: Vec<(u8, u8, f64, usize)> = nodes
        .iter()
        .enumerate()
        .map(|(index, node)| {
            let in_region = match region {
                None => true,
                Some(region) => node_in_region(region, node.region.as_deref(), &node.name),
            };
            let region_rank = if in_region { 0 } else { 1 };
            let latency_rank = match (node.avg, node.tested) {
                (Some(_), _) => 0,
                (None, true) => 2,
                (None, false) => 1,
            };
            (
                region_rank,
                latency_rank,
                node.avg.unwrap_or(f64::INFINITY),
                index,
            )
        })
        .collect();
    ranked.sort_by(|left, right| {
        left.0.cmp(&right.0).then(left.1.cmp(&right.1)).then(
            left.2
                .partial_cmp(&right.2)
                .unwrap_or(std::cmp::Ordering::Equal),
        )
    });
    ranked.into_iter().map(|(_, _, _, index)| index).collect()
}

// ---------------------------------------------------------------- 文案与格式

pub fn format_latency(value: Option<f64>) -> String {
    match value {
        Some(number) if number.is_finite() => format!("{} ms", number.round() as i64),
        _ => "--".to_string(),
    }
}

pub fn latency_tone(value: Option<f64>) -> &'static str {
    match value {
        Some(number) if number.is_finite() => {
            if number < 100.0 {
                "good"
            } else if number < 200.0 {
                "mid"
            } else {
                "bad"
            }
        }
        _ => "none",
    }
}

/// 加速时长：毫秒 → 00:00:23。
pub fn format_duration(ms: i64) -> String {
    let total = (ms.max(0)) / 1000;
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let seconds = total % 60;
    format!("{hours:02}:{minutes:02}:{seconds:02}")
}

/// 累计加速时长：口语化的「X 小时 Y 分钟」。累计量按秒跳没有意义，所以和单次计时分开。
pub fn format_total_duration(ms: i64) -> String {
    let minutes = ms.max(0) / 60_000;
    if minutes <= 0 {
        return "0 分钟".to_string();
    }
    let hours = minutes / 60;
    let rest = minutes % 60;
    if hours == 0 {
        return format!("{rest} 分钟");
    }
    if rest == 0 {
        format!("{hours} 小时")
    } else {
        format!("{hours} 小时 {rest} 分钟")
    }
}

/// 累计时长 = 已结算总量 + 本次连接已持续的时间。界面每秒调用，所以这里只做加法。
pub fn total_accel_ms(settled_ms: i64, connected: bool, connected_since: i64, now: i64) -> i64 {
    if !connected || connected_since <= 0 || now <= connected_since {
        return settled_ms.max(0);
    }
    settled_ms.max(0) + (now - connected_since)
}

/// 丢包率：0.02 → "2%"。
pub fn format_loss(value: Option<f64>) -> String {
    match value {
        Some(number) if number.is_finite() => format!("{}%", (number * 100.0).round() as i64),
        _ => "--".to_string(),
    }
}

/// 延迟采样 → 折线点，默认画布 100×32。
pub fn sparkline_points(values: &[f64], width: f64, height: f64, ceiling: f64) -> Vec<(f64, f64)> {
    let usable: Vec<f64> = values
        .iter()
        .copied()
        .filter(|value| value.is_finite() && *value >= 0.0)
        .collect();
    if usable.len() < 2 {
        return Vec::new();
    }
    let top = if ceiling > 0.0 {
        ceiling
    } else {
        usable.iter().copied().fold(1.0_f64, f64::max) * 1.2
    };
    let step = width / (usable.len() - 1) as f64;
    usable
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let x = (index as f64 * step * 10.0).round() / 10.0;
            let y = ((height - (value / top).min(1.0) * height) * 10.0).round() / 10.0;
            (x, y)
        })
        .collect()
}

/// 网络类型 → 界面文案。只认真实类型：
/// 浏览器的 `effectiveType`（"4g"）是网络质量，不是网络类型，不能拿来当类型显示。
pub fn network_label(kind: Option<&str>, subtype: Option<&str>) -> String {
    let Some(kind) = kind.map(str::trim).filter(|item| !item.is_empty()) else {
        return String::new();
    };
    let label = match kind.to_lowercase().as_str() {
        "wifi" => "Wi-Fi",
        "cellular" | "mobile" => "移动网络",
        "ethernet" | "wired" => "有线网络",
        "bluetooth" => "蓝牙网络",
        "wimax" => "WiMAX",
        "none" | "offline" => "离线",
        "vpn" => "VPN",
        _ => return String::new(),
    };
    let subtype = subtype.map(str::trim).unwrap_or("").to_uppercase();
    let cellular = matches!(kind.to_lowercase().as_str(), "cellular" | "mobile");
    if cellular && !subtype.is_empty() {
        format!("{label} · {subtype}")
    } else {
        label.to_string()
    }
}

pub fn network_text(kind: Option<&str>, subtype: Option<&str>) -> String {
    let label = network_label(kind, subtype);
    if label.is_empty() {
        "未知网络".to_string()
    } else {
        label
    }
}

/// 已加速时长：以连接成功那一刻为准，断开归零，重连重新计时。
pub fn accel_uptime(connected: bool, connected_since: i64, now: i64) -> i64 {
    if !connected || connected_since <= 0 {
        return 0;
    }
    (now - connected_since).max(0)
}

/// 区服胶囊/状态栏上的副标题：几条区内线路 / 直连 / 没有该区节点。
pub fn region_sub_text(mode: Option<&str>, nodes: usize) -> String {
    match mode {
        Some("direct") => return "直连".to_string(),
        Some("fallback") => return "无区内线路".to_string(),
        _ => {}
    }
    if nodes == 0 {
        String::new()
    } else {
        format!("{nodes} 条线路")
    }
}

/// 亚服 · 12 条线路 / 国服 · 直连。
pub fn region_summary(name: &str, mode: Option<&str>, nodes: usize) -> String {
    let sub = region_sub_text(mode, nodes);
    if sub.is_empty() {
        name.to_string()
    } else {
        format!("{name} · {sub}")
    }
}

/// 当前加速的区服是否走直连（界面据此说明"无需加速"和 UDP 提示）。
pub fn region_is_direct(mode: Option<&str>) -> bool {
    mode == Some("direct")
}
