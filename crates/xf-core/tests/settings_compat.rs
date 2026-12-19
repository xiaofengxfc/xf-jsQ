//! settings.json 兼容性：这里锁住的是 0.7.5 的真实文件格式，
//! 改动这些断言之前先确认新版不需要再读老文件。

use xf_core::settings::{
    normalize_test_url, Settings, DEFAULT_SUBSCRIPTION_UPDATE_INTERVAL, DEFAULT_TEST_URL,
    DEFAULT_TUN_MTU, MAX_SUBSCRIPTION_UPDATE_INTERVAL, MIN_SUBSCRIPTION_UPDATE_INTERVAL,
};

/// 取自 0.7.5 实际写出的文件，只把订阅地址换成了示例域名。
///
/// 老文件里的 `gameProcesses` / `steamPath` / `gamePaths` / `gameRegions` 已不再由本程序维护，
/// 但它们仍要作为未知键原样保留——回写时抹掉等于删用户数据。
const LEGACY_SETTINGS: &str = r#"{
  "subscriptionUrl": "https://example.com/sub",
  "mode": "tun",
  "autoSelect": true,
  "testUrl": "https://www.gstatic.com/generate_204",
  "autoInterval": 60,
  "fullTestInterval": 300,
  "samples": 3,
  "switchMargin": 20,
  "mixedPort": 7890,
  "controlPort": 9090,
  "splitChina": false,
  "gameProcesses": [],
  "steamPath": "",
  "gamePaths": {},
  "selectedNode": "🇭🇰 VLESS-独角鲸云-香港落地机",
  "pinnedNode": false,
  "tunStack": "mixed",
  "tunMtu": 9000,
  "urlTestInterval": 300,
  "tolerance": 30,
  "gameRegions": { "zzz": "na" }
}"#;

#[test]
fn reads_legacy_file() {
    let settings = Settings::parse(LEGACY_SETTINGS);
    assert_eq!(settings.subscription_url, "https://example.com/sub");
    assert_eq!(settings.mode, "tun");
    assert!(settings.tun_enabled());
    assert_eq!(settings.mixed_port(), 7890);
    assert_eq!(settings.control_port(), 9090);
    assert_eq!(settings.tun_mtu, 9000);
    assert_eq!(settings.selected_node, "🇭🇰 VLESS-独角鲸云-香港落地机");
}

#[test]
fn writes_the_same_key_names() {
    let written = Settings::parse(LEGACY_SETTINGS).to_json_value();
    let object = written.as_object().expect("settings 应序列化成对象");
    for key in [
        "subscriptionUrl",
        "mode",
        "autoSelect",
        "testUrl",
        "autoInterval",
        "samples",
        "switchMargin",
        "mixedPort",
        "controlPort",
        "selectedNode",
        "pinnedNode",
        "tunStack",
        "tunMtu",
        "urlTestInterval",
        "tolerance",
    ] {
        assert!(object.contains_key(key), "缺少字段 {key}");
    }
}

#[test]
fn legacy_tun_mtu_is_upgraded() {
    let settings = Settings::parse(r#"{"tunMtu": 1500}"#);
    assert_eq!(settings.tun_mtu, DEFAULT_TUN_MTU);
    // 用户自己填过的其它值不受影响。
    assert_eq!(Settings::parse(r#"{"tunMtu": 1400}"#).tun_mtu, 1400);
}

#[test]
fn a_broken_field_falls_back_alone() {
    // 旧版是在使用处 Number(x)||默认，所以一个坏字段不该带走整份设置。
    let settings = Settings::parse(
        r#"{"subscriptionUrl": "https://example.com/sub", "mixedPort": "abc", "samples": null}"#,
    );
    assert_eq!(settings.subscription_url, "https://example.com/sub");
    assert_eq!(settings.mixed_port(), 7890);
    assert_eq!(settings.samples, 3);
}

#[test]
fn unknown_keys_survive_a_round_trip() {
    let settings = Settings::parse(r#"{"futureFlag": {"a": [1, 2]}, "mode": "system"}"#);
    assert_eq!(settings.mode, "system");
    let rewritten = Settings::parse(&settings.to_json_pretty());
    assert_eq!(
        rewritten.extra.get("futureFlag"),
        settings.extra.get("futureFlag")
    );
    assert_eq!(rewritten.mode, "system");
}

#[test]
fn empty_or_garbage_file_means_defaults() {
    for text in ["", "   ", "not json", "[]", "null"] {
        let settings = Settings::parse(text);
        assert_eq!(
            settings,
            Settings::default(),
            "输入 {text:?} 应回落成默认值"
        );
    }
}

#[test]
fn test_url_needs_a_scheme() {
    assert_eq!(normalize_test_url(""), DEFAULT_TEST_URL);
    assert_eq!(normalize_test_url("  "), DEFAULT_TEST_URL);
    // 缺协议是历史上真实出现过的存法，必须回落。
    assert_eq!(
        normalize_test_url("www.gstatic.com/generate_204"),
        DEFAULT_TEST_URL
    );
    assert_eq!(normalize_test_url("ftp://example.com/x"), DEFAULT_TEST_URL);
    // 合法链接原样保留（含主机名规范成小写、补根路径）。
    assert_eq!(
        normalize_test_url("https://www.gstatic.com/generate_204"),
        "https://www.gstatic.com/generate_204"
    );
    assert_eq!(
        normalize_test_url("HTTP://Example.COM"),
        "http://example.com/"
    );
}

#[test]
fn ports_out_of_range_fall_back() {
    let settings = Settings::parse(r#"{"mixedPort": 0, "controlPort": 70000}"#);
    assert_eq!(settings.mixed_port(), 7890);
    assert_eq!(settings.control_port(), 9090);
    // 自定义端口仍然生效。
    let custom = Settings::parse(r#"{"mixedPort": 27890, "controlPort": 29090}"#);
    assert_eq!(custom.mixed_port(), 27890);
    assert_eq!(custom.control_port(), 29090);
}

#[test]
fn custom_rules_round_trip_and_removed_strict_global_is_dropped() {
    let settings = Settings::parse(
        r#"{"strictGlobal": true, "customRules": ["DOMAIN-SUFFIX,example.com,DIRECT", "PROCESS-NAME,game.exe,GAME"]}"#,
    );
    assert_eq!(settings.custom_rules.len(), 2);
    let rewritten = Settings::parse(&settings.to_json_pretty());
    assert_eq!(rewritten.custom_rules, settings.custom_rules);
    let written = settings.to_json_value();
    assert!(!written
        .as_object()
        .expect("对象")
        .contains_key("strictGlobal"));

    // 坏字段只回落自己：customRules 不是字符串数组时清空，其它字段照旧。
    let broken =
        Settings::parse(r#"{"subscriptionUrl": "https://example.com/sub", "customRules": "oops"}"#);
    assert!(broken.custom_rules.is_empty());
    assert_eq!(broken.subscription_url, "https://example.com/sub");
}

#[test]
fn removed_split_china_setting_is_ignored_and_dropped() {
    let settings =
        Settings::parse(r#"{"splitChina": true, "subscriptionUrl": "https://example.com/sub"}"#);
    assert_eq!(settings.subscription_url, "https://example.com/sub");
    let written = settings.to_json_value();
    assert!(!written
        .as_object()
        .expect("对象")
        .contains_key("splitChina"));
}

#[test]
fn removed_full_test_interval_setting_is_ignored_and_dropped() {
    let settings = Settings::parse(
        r#"{"fullTestInterval": 600, "subscriptionUrl": "https://example.com/sub"}"#,
    );
    assert_eq!(settings.subscription_url, "https://example.com/sub");
    let written = settings.to_json_value();
    assert!(!written
        .as_object()
        .expect("对象")
        .contains_key("fullTestInterval"));
}

#[test]
fn auto_subscription_update_defaults_and_round_trip() {
    let defaults = Settings::parse(LEGACY_SETTINGS);
    assert!(defaults.auto_update_subscription);
    assert_eq!(
        defaults.subscription_update_interval,
        DEFAULT_SUBSCRIPTION_UPDATE_INTERVAL
    );
    // 老文件回写后带上新字段，读回来保持一致。
    let custom =
        Settings::parse(r#"{"autoUpdateSubscription": false, "subscriptionUpdateInterval": 60}"#);
    assert!(!custom.auto_update_subscription);
    assert_eq!(custom.subscription_update_interval_minutes(), 60);
    let rewritten = Settings::parse(&custom.to_json_pretty());
    assert!(!rewritten.auto_update_subscription);
    assert_eq!(rewritten.subscription_update_interval, 60);
}

#[test]
fn subscription_update_interval_is_clamped() {
    // 0 / 负数按迁移规则回落默认值，其余越界值夹到上下限。
    assert_eq!(
        Settings::parse(r#"{"subscriptionUpdateInterval": 0}"#).subscription_update_interval,
        DEFAULT_SUBSCRIPTION_UPDATE_INTERVAL
    );
    assert_eq!(
        Settings::parse(r#"{"subscriptionUpdateInterval": 1}"#)
            .subscription_update_interval_minutes(),
        MIN_SUBSCRIPTION_UPDATE_INTERVAL
    );
    assert_eq!(
        Settings::parse(r#"{"subscriptionUpdateInterval": 999999}"#)
            .subscription_update_interval_minutes(),
        MAX_SUBSCRIPTION_UPDATE_INTERVAL
    );
}

#[test]
fn pretty_output_uses_two_spaces() {
    let text = Settings::parse(LEGACY_SETTINGS).to_json_pretty();
    assert!(
        text.starts_with("{\n  \""),
        "应与旧版 JSON.stringify(x, null, 2) 一致"
    );
    assert!(!text.ends_with('\n'));
}
