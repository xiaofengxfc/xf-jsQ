//! 更新检查的兼容性测试（不打网络：只验版本比较与产物挑选）。

use xf_net::updates::{is_newer, newer_release, pick_installer, Release, ReleaseAsset};

fn asset(name: &str) -> ReleaseAsset {
    ReleaseAsset {
        name: name.to_string(),
        size: 1,
        url: String::new(),
    }
}

#[test]
fn version_comparison_handles_multi_digit_segments() {
    // 字符串比较会把 0.7.10 判成小于 0.7.9，这是最常见的更新检查 bug。
    assert!(is_newer("0.7.10", "0.7.9"));
    assert!(is_newer("0.8.0", "0.7.5"));
    assert!(is_newer("v0.8.0", "v0.7.5"));
    assert!(!is_newer("0.7.5", "0.7.5"));
    assert!(!is_newer("0.7.4", "0.7.5"));
    assert!(is_newer("1.0.0", "0.99.99"));
}

#[test]
fn installer_is_picked_by_suffix_not_position() {
    // 旧版发布的产物顺序里 latest.yml 和 blockmap 会排在安装包前面。
    let assets = vec![
        asset("latest.yml"),
        asset("XF-Accelerator-Setup-0.7.5.exe.blockmap"),
        asset("XF-Accelerator-Setup-0.7.5.exe"),
        asset("app-release.apk"),
    ];
    let picked = pick_installer(&assets, &[".exe"]).expect("应挑到 exe");
    assert_eq!(picked.name, "XF-Accelerator-Setup-0.7.5.exe");

    let apk = pick_installer(&assets, &[".apk"]).expect("应挑到 apk");
    assert_eq!(apk.name, "app-release.apk");

    assert!(pick_installer(&assets, &[".msi"]).is_none());
}

#[test]
fn changelog_items_strip_markdown_decoration() {
    let notes = "## 本次更新\n\n- 测速不再把可用节点误判成不可用\n* 节点列表按实测延迟排序\n+ 修复时长结算\n\n普通段落也保留";
    let items = xf_net::updates::changelog_items(notes);
    assert_eq!(
        items,
        vec![
            "本次更新".to_string(),
            "测速不再把可用节点误判成不可用".to_string(),
            "节点列表按实测延迟排序".to_string(),
            "修复时长结算".to_string(),
            "普通段落也保留".to_string(),
        ]
    );
    assert!(xf_net::updates::changelog_items("").is_empty());
    // 重复条目只留一条（release notes 里常见重复的模板行）。
    let dup = xf_net::updates::changelog_items("- 同一行\n- 同一行");
    assert_eq!(dup.len(), 1);
    // 只有标记没有内容的标题不单独成条（真实 notes 里 `### 修复` 会变成空壳）。
    let headings = xf_net::updates::changelog_items("## 本次更新\n### 修复\n- 修好了某个问题");
    assert_eq!(
        headings,
        vec!["本次更新".to_string(), "修好了某个问题".to_string()]
    );
}

#[test]
fn only_a_newer_release_counts_as_an_update() {
    let release = Release {
        tag: "v0.7.5".to_string(),
        version: "0.7.5".to_string(),
        name: "XF Accelerator v0.7.5".to_string(),
        notes: String::new(),
        assets: Vec::new(),
    };
    assert!(newer_release(&release, "0.7.4").is_some());
    assert!(newer_release(&release, "0.7.5").is_none());
    assert!(newer_release(&release, "0.8.0").is_none());
}
