//! 区服判定兼容性：对照 0.7.5 的 test/regions.test.js 里的纯函数断言。

use serde_json::json;
use xf_core::regions::{
    default_region_id, game_regions_for, is_global_install_path, is_intl_region, node_in_region,
    node_region, node_region_label, normalize_region, pick_region, region_plan, region_targets,
    PlanMode, Region,
};

fn region(id: &str, target: &str) -> Region {
    Region {
        id: id.to_string(),
        name: String::new(),
        target: target.to_string(),
        domains: Vec::new(),
    }
}

fn names(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_string()).collect()
}

#[test]
fn recognizes_regions_from_the_node_name() {
    let cases = [
        ("🇭🇰 香港 01", "hk"),
        ("香港 IEPL-01", "hk"),
        ("JP-东京-02", "jp"),
        ("日本大阪", "jp"),
        ("新加坡 狮城 03", "sg"),
        ("US-LA-01", "us"),
        ("🇺🇸 洛杉矶 02", "us"),
        ("首尔 01", "kr"),
        ("法兰克福 DE-01", "de"),
        ("江苏移动中转", "cn"),
    ];
    for (name, expected) in cases {
        assert_eq!(node_region(name), expected, "节点名 {name}");
    }
}

#[test]
fn relay_names_take_the_last_region() {
    // 机场把中转链路写成「入口 出口」，出口在后面。
    assert_eq!(node_region("香港中转 日本"), "jp");
    assert_eq!(node_region("沪日 IEPL"), "jp");
    assert_eq!(node_region("深港 01"), "hk");
}

#[test]
fn trailing_variant_tags_do_not_override_the_region() {
    // 回归：真实订阅里的节点名结尾带 `-th`（机场的版本标记），
    // 旧实现按"最后一个命中胜出"把香港节点判成了泰国。
    assert_eq!(node_region("HY2-独角鲸云-HK香港落地机-th"), "hk");
    assert_eq!(node_region("VLESS-优选-独角鲸云-HK香港落地机-th"), "hk");
    // 结尾是数字或较长单词时不剥离，行为保持不变。
    assert_eq!(node_region("US-LA-01"), "us");
    assert_eq!(node_region("Edge-香港-IPLC"), "hk");
    // 中转链路仍然按出口判定（结尾是中文，不受影响）。
    assert_eq!(node_region("香港中转-日本"), "jp");
}

#[test]
fn unknown_names_stay_unassigned() {
    assert_eq!(node_region("节点 01"), "");
    assert_eq!(node_region(""), "");
    assert_eq!(node_region("   "), "");
    assert_eq!(node_region_label(""), "");
    assert_eq!(node_region_label("hk"), "香港");
}

#[test]
fn cn2_is_a_route_code_not_a_domestic_exit() {
    // CN2 GIA 多半落在洛杉矶，按 "cn" 认会把美国节点算成国服线路。
    assert_ne!(node_region("CN2 GIA 洛杉矶"), "cn");
    assert_eq!(node_region("CN2 GIA 洛杉矶"), "us");
    // 但 "CN 中转 / CN-01" 是真正的国内出口。
    assert_eq!(node_region("CN 中转 01"), "cn");
    assert_eq!(node_region("CN-01 回国"), "cn");
}

#[test]
fn candidates_follow_preset_priority_and_keep_subscription_order() {
    let nodes = [
        "美国洛杉矶 01",
        "新加坡 01",
        "日本东京 01",
        "台北 01",
        "香港 01",
        "香港 02",
        "首尔 01",
    ];
    let plan = region_plan(Some(&region("asia", "asia")), &nodes);
    assert_eq!(
        plan.candidates,
        names(&[
            "香港 01",
            "香港 02",
            "台北 01",
            "日本东京 01",
            "首尔 01",
            "新加坡 01"
        ])
    );
}

#[test]
fn plan_modes_cover_node_fallback_direct_and_auto() {
    let nodes = ["香港 01", "美国洛杉矶 01"];
    let asia = region_plan(Some(&region("asia", "asia")), &nodes);
    assert_eq!(asia.mode, PlanMode::Node);
    assert_eq!(asia.candidates, names(&["香港 01"]));
    assert_eq!(asia.targets, names(&["hk", "tw", "jp", "kr", "sg"]));

    assert_eq!(
        region_plan(Some(&region("eu", "eu")), &nodes).mode,
        PlanMode::Fallback
    );
    // 国服没有国内节点时不能"绕去香港"：直连才是加速器的做法。
    assert_eq!(
        region_plan(Some(&region("cn", "cn")), &nodes).mode,
        PlanMode::Direct
    );
    let auto = region_plan(None, &nodes);
    assert_eq!(auto.mode, PlanMode::Auto);
    assert!(auto.candidates.is_empty() && auto.targets.is_empty());
}

#[test]
fn node_in_region_without_constraint_accepts_everything() {
    let asia = region("asia", "asia");
    assert!(node_in_region(&asia, Some("hk"), ""));
    assert!(!node_in_region(&asia, Some("us"), ""));
    assert!(node_in_region(&region("auto", "auto"), Some("us"), ""));
    assert!(node_in_region(&asia, None, "香港 01"));
}

#[test]
fn curated_table_covers_multi_region_and_domestic_only_games() {
    let genshin = game_regions_for("genshin", None);
    assert_eq!(
        genshin
            .iter()
            .map(|item| item.id.as_str())
            .collect::<Vec<_>>(),
        ["cn", "asia", "na", "eu"]
    );
    assert!(genshin[0].domains.iter().any(|item| item == "mihoyo.com"));
    assert!(genshin[1]
        .domains
        .iter()
        .any(|item| item == "hoyoverse.com"));
    assert!(
        !genshin[0]
            .domains
            .iter()
            .any(|item| item == "hoyoverse.com"),
        "国服不该带上国际服域名"
    );

    let lol = game_regions_for("lol", None);
    assert_eq!(
        lol.iter().map(|item| item.id.as_str()).collect::<Vec<_>>(),
        ["cn", "tw", "kr", "na", "eu"]
    );

    let crossfire = game_regions_for("crossfire", None);
    assert_eq!(crossfire.len(), 1);
    assert_eq!(crossfire[0].id, "cn");
    assert_eq!(crossfire[0].name, "国服");
    assert_eq!(crossfire[0].target, "cn");
    assert!(crossfire[0].domains.is_empty());

    // 单机/社区服游戏没有区服概念：界面就不显示区服选择。
    assert!(game_regions_for("eldenring", None).is_empty());
    assert!(game_regions_for("steam", None).is_empty());
}

#[test]
fn catalog_provided_regions_are_normalized() {
    let catalog = vec![json!({
        "id": "sea", "name": "东南亚服", "target": "sea", "domains": ["Example.COM", "bad domain"]
    })];
    let regions = game_regions_for("custom", Some(&catalog));
    assert_eq!(regions.len(), 1);
    assert_eq!(regions[0].id, "sea");
    assert_eq!(regions[0].name, "东南亚服");
    assert_eq!(regions[0].target, "sea");
    assert_eq!(regions[0].domains, vec!["example.com".to_string()]);
}

#[test]
fn saved_region_falls_back_to_the_first_entry() {
    let regions = game_regions_for("pubg", None);
    assert_eq!(
        pick_region(&regions, "na").map(|item| item.id.as_str()),
        Some("na")
    );
    assert_eq!(
        pick_region(&regions, "不存在的服").map(|item| item.id.as_str()),
        Some("asia"),
        "回退到列表第一项"
    );
    assert!(pick_region(&[], "na").is_none());
}

#[test]
fn normalize_region_drops_garbage_and_unknown_targets() {
    assert!(normalize_region(&json!(null)).is_none());
    assert!(normalize_region(&json!({ "name": "没有 id" })).is_none());
    let region = normalize_region(&json!({
        "id": "asia", "name": "", "target": "火星", "domains": ["a.com", "a.com", " "]
    }))
    .expect("应保留");
    assert_eq!(region.id, "asia");
    assert_eq!(region.name, "asia", "name 缺省时用 id");
    assert_eq!(region.target, "auto", "不认识的 target 退回 auto");
    assert_eq!(region.domains, vec!["a.com".to_string()]);
}

#[test]
fn intl_client_is_recognized_by_install_path() {
    assert!(is_global_install_path(
        "D:\\Game\\HoYoPlay\\games\\ZenlessZoneZero Game\\ZenlessZoneZero.exe"
    ));
    assert!(is_global_install_path(
        "D:\\Game\\HoYoPlay\\1.20.1.392\\ico\\nap_global.ico"
    ));
    assert!(!is_global_install_path(
        "C:\\Program Files\\miHoYo Launcher\\games\\ZenlessZoneZero Game\\ZenlessZoneZero.exe"
    ));
    assert!(!is_global_install_path(
        "D:\\游戏\\米哈游启动器\\绝区零\\ZenlessZoneZero.exe"
    ));
    assert!(!is_global_install_path(
        "D:\\SteamLibrary\\steamapps\\common\\CS2\\game\\bin\\win64\\cs2.exe"
    ));
    assert!(!is_global_install_path(""));

    assert!(is_intl_region(&region("asia", "asia")));
    assert!(!is_intl_region(&region("cn", "cn")));
}

#[test]
fn default_region_prefers_intl_for_intl_clients() {
    let zzz = game_regions_for("zzz", None);
    assert_eq!(default_region_id(&zzz, false), "cn", "国服客户端默认国服");
    assert_eq!(
        default_region_id(&zzz, true),
        "asia",
        "国际客户端默认亚服，不能落在国服·直连上"
    );
    let domestic_only = game_regions_for("crossfire", None);
    assert_eq!(
        default_region_id(&domestic_only, true),
        "cn",
        "没有国际服条目时照旧"
    );
    assert_eq!(default_region_id(&[], true), "");
}

#[test]
fn super_animal_royale_uses_the_four_in_game_regions() {
    // 游戏主菜单只有 AS / NA / EU / SA 四档，没有国服。
    let regions = game_regions_for("superanimalroyale", None);
    let ids: Vec<&str> = regions.iter().map(|item| item.id.as_str()).collect();
    assert_eq!(ids, ["asia", "na", "eu", "sa"]);
    let targets: Vec<&str> = regions.iter().map(|item| item.target.as_str()).collect();
    assert_eq!(targets, ["asia", "na", "eu", "br"], "南美服落到巴西节点");
    assert!(
        regions.iter().all(|item| item.target != "cn"),
        "多一条国服条目会让国区玩家被判成直连"
    );
    assert_eq!(default_region_id(&regions, false), "asia", "默认亚服");
}

#[test]
fn every_mobile_game_id_has_regions() {
    // 手机端和电脑端共用一张表：缺条目就意味着手机上看不到区服选择。
    let android_ids = [
        "genshin",
        "starrail",
        "zzz",
        "honkai3",
        "wuthering",
        "punishing",
        "snowbreak",
        "towerfantasy",
        "lolm",
        "pubgm",
        "pubgm_global",
        "codm",
        "identityv",
        "cfm",
        "dnfm",
        "qqspeedm",
        "delta_m",
        "honorofkings",
        "naraka_m",
        "mlbb",
        "aov",
        "freefire",
        "farlight",
        "mahjong",
        "brawlstars",
        "clashroyale",
        "knivesout",
    ];
    for id in android_ids {
        assert!(
            !game_regions_for(id, None).is_empty(),
            "{id} 没有区服条目，手机端会看不到区服选择"
        );
    }
}

#[test]
fn presets_are_ordered_and_complete() {
    assert_eq!(region_targets("asia"), vec!["hk", "tw", "jp", "kr", "sg"]);
    assert_eq!(
        region_targets("sea"),
        vec!["sg", "my", "th", "vn", "id", "ph", "hk"]
    );
    assert!(region_targets("auto").is_empty());
    assert!(region_targets("不存在").is_empty());
}
