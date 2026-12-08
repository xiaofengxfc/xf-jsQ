//! 区服模型：游戏服务器在哪，就用哪里的出口节点。
//!
//! 加速器和梯子的区别就在这：梯子永远"哪条快用哪条"，加速器先认区服，
//! 再在区服对应的节点里选最快的一条。这里只放纯函数与数据，两端共用。

use crate::regions_data::{RawRegion, GAME_REGIONS, REGION_LABELS, REGION_PRESETS, REGION_WORDS};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 关键词的匹配方式，对应旧版用正则写的前后顾：
/// 拉丁字母缩写要按词边界匹配（"rus" 里不算 us），中文词直接按子串。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegionWord {
    Literal(&'static str),
    AsciiWord(&'static str),
    /// "CN2 GIA" 是回程优化线路的代号，后面跟数字时不算国内出口。
    AsciiWordNoDigit(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Region {
    pub id: String,
    pub name: String,
    pub target: String,
    pub domains: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanMode {
    Auto,
    Node,
    Fallback,
    Direct,
}

impl PlanMode {
    pub fn as_str(self) -> &'static str {
        match self {
            PlanMode::Auto => "auto",
            PlanMode::Node => "node",
            PlanMode::Fallback => "fallback",
            PlanMode::Direct => "direct",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegionPlan {
    pub mode: PlanMode,
    pub candidates: Vec<String>,
    pub targets: Vec<String>,
}

/// 节点 → 出口区域代码，认不出来返回空字符串。
///
/// 按名字判而不是按 server/IP：同一机场几十个节点常共用同一个 CDN 入口域名和 IP，
/// 只有名字里的「香港 / 日本 / 洛杉矶」这类字样能区分出口在哪。
/// 取最后一个命中的区域：机场习惯把中转链路写成「入口 出口」（沪日 / 上海 → 洛杉矶）。
pub fn node_region(name: &str) -> String {
    let raw = name.trim().to_lowercase();
    if raw.is_empty() {
        return String::new();
    }
    let stripped = strip_trailing_tag(&raw);
    if stripped.len() != raw.len() {
        let found = match_region(stripped);
        if !found.is_empty() {
            return found;
        }
        // 剥掉结尾标记后什么都认不出来，说明那个短横段本身就是唯一的地区代码
        // （`IEPL-HK`、`0.5x-HK`、`CN2-GIA-LAX`），退回去按完整名字判。
    }
    match_region(&raw)
}

/// "最后一个命中的区域胜出"：机场把中转写成「入口 出口」时，出口才是真正落地的地方。
fn match_region(text: &str) -> String {
    let mut found = String::new();
    for (code, words) in REGION_WORDS {
        if words.iter().any(|word| word_matches(text, word)) {
            found = (*code).to_string();
        }
    }
    found
}

/// 去掉名称结尾的短横字母段（`-th`、`-jp`、`-lax` 这类）。
///
/// 机场常用结尾标记线路版本，但它们会命中两字母国家码规则，把前面写明的地区覆盖掉：
/// `HY2-独角鲸云-HK香港落地机-th` 按"最后一个命中区域胜出"会被判成泰国。
/// 只在结尾是最多 3 个字母时剥离，所以 `US-LA-01`（数字结尾）、
/// `Edge-香港-IPLC`（4 个字母）都不受影响。
fn strip_trailing_tag(name: &str) -> &str {
    let Some(index) = name.rfind('-') else {
        return name;
    };
    let tail = &name[index + 1..];
    if !tail.is_empty()
        && tail.len() <= 3
        && tail
            .chars()
            .all(|character| character.is_ascii_alphabetic())
    {
        return &name[..index];
    }
    name
}

fn word_matches(text: &str, word: &RegionWord) -> bool {
    match word {
        RegionWord::Literal(literal) => text.contains(*literal),
        RegionWord::AsciiWord(ascii) => ascii_boundary_match(text, ascii, false),
        RegionWord::AsciiWordNoDigit(ascii) => ascii_boundary_match(text, ascii, true),
    }
}

fn ascii_boundary_match(text: &str, word: &str, block_digit: bool) -> bool {
    let bytes = text.as_bytes();
    let mut cursor = 0;
    while let Some(offset) = text[cursor..].find(word) {
        let start = cursor + offset;
        let end = start + word.len();
        let before_ok = start == 0 || !bytes[start - 1].is_ascii_lowercase();
        let after_ok = match bytes.get(end) {
            None => true,
            Some(byte) => !byte.is_ascii_lowercase() && !(block_digit && byte.is_ascii_digit()),
        };
        if before_ok && after_ok {
            return true;
        }
        // word 全是 ASCII，start + 1 一定落在字符边界上。
        cursor = start + 1;
    }
    false
}

pub fn node_region_label(code: &str) -> String {
    REGION_LABELS
        .iter()
        .find(|(key, _)| *key == code)
        .map(|(_, label)| (*label).to_string())
        .unwrap_or_default()
}

/// 区服 → 可接受的节点区域，按优先级排列。空列表表示不限制出口。
pub fn region_targets(target: &str) -> Vec<&'static str> {
    REGION_PRESETS
        .iter()
        .find(|(key, _)| *key == target)
        .map(|(_, list)| list.to_vec())
        .unwrap_or_default()
}

pub fn region_target_names() -> Vec<&'static str> {
    REGION_PRESETS.iter().map(|(key, _)| *key).collect()
}

pub fn normalize_region(value: &Value) -> Option<Region> {
    let object = value.as_object()?;
    let id = clean_text(object.get("id"), 32);
    if id.is_empty() {
        return None;
    }
    let raw_target = object
        .get("target")
        .map(value_to_string)
        .unwrap_or_default();
    let target = if region_target_names().contains(&raw_target.as_str()) {
        raw_target
    } else {
        "auto".to_string()
    };
    let name = clean_text(object.get("name"), 24);
    let name = if name.is_empty() { id.clone() } else { name };
    Some(Region {
        id,
        name,
        target,
        domains: clean_domains(object.get("domains")),
    })
}

fn region_from_raw(raw: &RawRegion) -> Region {
    Region {
        id: raw.id.to_string(),
        name: raw.name.to_string(),
        target: raw.target.to_string(),
        domains: raw.domains.iter().map(|item| (*item).to_string()).collect(),
    }
}

fn clean_text(value: Option<&Value>, max: usize) -> String {
    value
        .map(value_to_string)
        .unwrap_or_default()
        .trim()
        .chars()
        .take(max)
        .collect()
}

fn clean_domains(value: Option<&Value>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let Some(items) = value.and_then(Value::as_array) else {
        return out;
    };
    for item in items {
        let domain = value_to_string(item)
            .trim()
            .chars()
            .take(120)
            .collect::<String>()
            .to_lowercase();
        let domain = domain.trim_start_matches('.').to_string();
        if domain.is_empty() || !is_valid_domain(&domain) || out.contains(&domain) {
            continue;
        }
        out.push(domain);
    }
    out
}

fn is_valid_domain(domain: &str) -> bool {
    let bytes = domain.as_bytes();
    let Some(first) = bytes.first() else {
        return false;
    };
    if !first.is_ascii_alphanumeric() {
        return false;
    }
    let allowed = bytes
        .iter()
        .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'.' || *byte == b'-');
    if !allowed {
        return false;
    }
    let Some(dot) = domain.rfind('.') else {
        return false;
    };
    let tld = &domain[dot + 1..];
    tld.len() >= 2 && tld.bytes().all(|byte| byte.is_ascii_lowercase())
}

/// 一款游戏可选的区服。优先用内置区服表，其次用清单里自带的数据。
pub fn game_regions_for(game_id: &str, catalog_regions: Option<&[Value]>) -> Vec<Region> {
    if let Some((_, list)) = GAME_REGIONS.iter().find(|(id, _)| *id == game_id) {
        if !list.is_empty() {
            return list.iter().map(region_from_raw).collect();
        }
    }
    catalog_regions
        .unwrap_or(&[])
        .iter()
        .filter_map(normalize_region)
        .collect()
}

/// 记住的区服失效（换游戏/数据更新）时回退到列表第一项。
pub fn pick_region<'a>(regions: &'a [Region], saved_id: &str) -> Option<&'a Region> {
    if regions.is_empty() {
        return None;
    }
    regions
        .iter()
        .find(|region| region.id == saved_id)
        .or_else(|| regions.first())
}

/// 装的是不是国际客户端。同一款二游的国服与国际服 exe 名往往完全一样，
/// 能区分的只有安装路径：国服走 miHoYo Launcher，国际服走 HoYoPlay。
pub fn is_global_install_path(path_text: &str) -> bool {
    let text = path_text.replace('/', "\\").to_lowercase();
    if text.is_empty() {
        return false;
    }
    if text.contains("mihoyo launcher") || text.contains("米哈游") {
        return false;
    }
    ["hoyoplay", "hoyoverse", "oversea", "_global"]
        .iter()
        .any(|needle| text.contains(needle))
}

pub fn is_intl_region(region: &Region) -> bool {
    matches!(region.id.as_str(), "asia" | "na" | "eu") || region.name.contains("国际服")
}

/// 没存过区服时默认选哪个：国际客户端默认落在国际服，
/// 否则会判定成国服直连，用户看到的是"无需加速"。
pub fn default_region_id(regions: &[Region], global_install: bool) -> String {
    let Some(first) = regions.first() else {
        return String::new();
    };
    if global_install {
        if let Some(intl) = regions.iter().find(|region| is_intl_region(region)) {
            return intl.id.clone();
        }
    }
    first.id.clone()
}

/// 区服匹配的节点下标，按预设优先级排序，同级保持订阅顺序。
pub fn region_candidate_indices(region: &Region, node_names: &[&str]) -> Vec<usize> {
    let targets = region_targets(&region.target);
    if targets.is_empty() {
        return Vec::new();
    }
    let mut ranked: Vec<(usize, usize)> = Vec::new();
    for (index, name) in node_names.iter().enumerate() {
        let code = node_region(name);
        if let Some(rank) = targets.iter().position(|target| *target == code) {
            ranked.push((rank, index));
        }
    }
    ranked.sort_by_key(|(rank, _)| *rank);
    ranked.into_iter().map(|(_, index)| index).collect()
}

pub fn region_plan(region: Option<&Region>, node_names: &[&str]) -> RegionPlan {
    let Some(region) = region else {
        return RegionPlan {
            mode: PlanMode::Auto,
            candidates: Vec::new(),
            targets: Vec::new(),
        };
    };
    let targets: Vec<String> = region_targets(&region.target)
        .iter()
        .map(|item| (*item).to_string())
        .collect();
    let indices = region_candidate_indices(region, node_names);
    if indices.is_empty() {
        if targets.is_empty() {
            // `target=auto` 的区服不限制出口：不是"没有区内线路"，别提示用户。
            return RegionPlan {
                mode: PlanMode::Auto,
                candidates: Vec::new(),
                targets,
            };
        }
        let mode = if targets.iter().any(|target| target == "cn") {
            PlanMode::Direct
        } else {
            PlanMode::Fallback
        };
        return RegionPlan {
            mode,
            candidates: Vec::new(),
            targets,
        };
    }
    RegionPlan {
        mode: PlanMode::Node,
        candidates: indices
            .into_iter()
            .map(|index| node_names[index].to_string())
            .collect(),
        targets,
    }
}

/// 节点是否属于当前区服；没有区服约束时一律算匹配。
pub fn node_in_region(region: &Region, explicit_region: Option<&str>, node_name: &str) -> bool {
    let targets = region_targets(&region.target);
    if targets.is_empty() {
        return true;
    }
    let code = match explicit_region {
        Some(code) => code.to_string(),
        None => node_region(node_name),
    };
    targets.contains(&code.as_str())
}

pub fn region_label(region: &Region) -> String {
    let label = match region.target.as_str() {
        "cn" => "国内",
        "asia" => "亚洲",
        "sea" => "东南亚",
        "na" => "北美",
        "eu" => "欧洲",
        "ru" => "俄罗斯",
        "auto" => "自动",
        _ => "",
    };
    if label.is_empty() {
        region.name.clone()
    } else {
        label.to_string()
    }
}

fn value_to_string(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    }
}
