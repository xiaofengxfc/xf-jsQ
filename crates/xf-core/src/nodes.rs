//! 节点列表的筛选与排序：两端（桌面 egui、Android Compose）共用同一套规则。
//!
//! 规则刻意保持简单、稳定：
//! - 关键词匹配名称 / 类型 / 地址，忽略大小写；
//! - 「仅可用」只保留有有效延迟结果的节点（未测过和测了不通的都算不可用）；
//! - 收藏节点固定排在最前；
//! - 延迟优先时按延迟升序，没有延迟的排在组尾，相同延迟保持原顺序；
//! - 默认排序保持输入顺序（订阅顺序）。

#[derive(Debug, Clone, Default, PartialEq)]
pub struct NodeSortItem {
    pub name: String,
    pub kind: String,
    pub server: String,
    pub latency: Option<f64>,
}

fn valid_latency(item: &NodeSortItem) -> Option<f64> {
    item.latency.filter(|value| value.is_finite())
}

fn matches(item: &NodeSortItem, keyword: &str, only_available: bool) -> bool {
    if only_available && valid_latency(item).is_none() {
        return false;
    }
    if keyword.is_empty() {
        return true;
    }
    item.name.to_lowercase().contains(keyword)
        || item.kind.to_lowercase().contains(keyword)
        || item.server.to_lowercase().contains(keyword)
}

/// 返回筛选并排序后的原数组下标。
pub fn order_nodes(
    items: &[NodeSortItem],
    query: &str,
    only_available: bool,
    sort_latency: bool,
    favorites: &[String],
) -> Vec<usize> {
    let keyword = query.trim().to_lowercase();
    let favorite_set: std::collections::HashSet<&str> =
        favorites.iter().map(String::as_str).collect();
    let is_favorite = |index: usize| favorite_set.contains(items[index].name.as_str());

    let mut indices: Vec<usize> = items
        .iter()
        .enumerate()
        .filter(|(_, item)| matches(item, &keyword, only_available))
        .map(|(index, _)| index)
        .collect();

    if sort_latency {
        indices.sort_by(|&a, &b| {
            is_favorite(b)
                .cmp(&is_favorite(a))
                .then_with(
                    || match (valid_latency(&items[a]), valid_latency(&items[b])) {
                        (Some(left), Some(right)) => left.total_cmp(&right),
                        (Some(_), None) => std::cmp::Ordering::Less,
                        (None, Some(_)) => std::cmp::Ordering::Greater,
                        (None, None) => std::cmp::Ordering::Equal,
                    },
                )
                .then_with(|| a.cmp(&b))
        });
    } else {
        // 稳定排序：收藏组内仍保持订阅顺序。
        indices.sort_by_key(|&index| !is_favorite(index));
    }
    indices
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str, kind: &str, server: &str, latency: Option<f64>) -> NodeSortItem {
        NodeSortItem {
            name: name.to_string(),
            kind: kind.to_string(),
            server: server.to_string(),
            latency,
        }
    }

    fn sample() -> Vec<NodeSortItem> {
        vec![
            item("香港 01", "vmess", "hk.example", Some(80.0)),
            item("日本 02", "vless", "jp.example", Some(45.0)),
            item("美国 03", "trojan", "us.example", None),
            item("新加坡 04", "hysteria2", "sg.example", Some(120.0)),
        ]
    }

    fn names(items: &[NodeSortItem], order: &[usize]) -> Vec<String> {
        order.iter().map(|&i| items[i].name.clone()).collect()
    }

    #[test]
    fn keyword_matches_name_kind_and_server_case_insensitively() {
        let items = sample();
        assert_eq!(
            names(&items, &order_nodes(&items, "  JP ", false, false, &[])),
            vec!["日本 02"]
        );
        assert_eq!(
            names(&items, &order_nodes(&items, "TROJAN", false, false, &[])),
            vec!["美国 03"]
        );
        assert_eq!(
            names(
                &items,
                &order_nodes(&items, "hk.EXAMPLE", false, false, &[])
            ),
            vec!["香港 01"]
        );
        assert_eq!(order_nodes(&items, "不存在", false, false, &[]).len(), 0);
    }

    #[test]
    fn only_available_hides_untested_and_dead_nodes() {
        let items = sample();
        assert_eq!(
            order_nodes(&items, "", true, false, &[]).len(),
            3,
            "没有延迟结果的节点不应出现在仅可用列表里"
        );
    }

    #[test]
    fn favorites_are_pinned_and_latency_sort_is_stable() {
        let items = sample();
        assert_eq!(
            names(&items, &order_nodes(&items, "", false, false, &[])),
            vec!["香港 01", "日本 02", "美国 03", "新加坡 04"]
        );
        assert_eq!(
            names(
                &items,
                &order_nodes(&items, "", false, false, &["美国 03".to_string()])
            ),
            vec!["美国 03", "香港 01", "日本 02", "新加坡 04"]
        );
        assert_eq!(
            names(&items, &order_nodes(&items, "", false, true, &[])),
            vec!["日本 02", "香港 01", "新加坡 04", "美国 03"]
        );
        assert_eq!(
            names(
                &items,
                &order_nodes(&items, "", false, true, &["新加坡 04".to_string()])
            ),
            vec!["新加坡 04", "日本 02", "香港 01", "美国 03"]
        );

        // 相同延迟保持输入顺序
        let tied = vec![
            item("A", "ss", "1", Some(50.0)),
            item("B", "ss", "2", Some(50.0)),
        ];
        assert_eq!(
            names(&tied, &order_nodes(&tied, "", false, true, &[])),
            vec!["A", "B"]
        );
    }

    #[test]
    fn non_finite_latency_is_treated_as_unavailable() {
        let items = vec![
            item("坏值", "ss", "1", Some(f64::NAN)),
            item("正常", "ss", "2", Some(30.0)),
        ];
        assert_eq!(order_nodes(&items, "", true, true, &[]), vec![1]);
    }
}
