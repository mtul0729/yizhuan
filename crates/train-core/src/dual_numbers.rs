//! 双编号车次别名：解析 `车次双编号.txt`，供在线查询与停站选择共用。

use std::collections::{HashMap, HashSet};

use crate::online::normalize_online_compare_train_code;
use crate::text::split_lines;

/// 解析双编号文件，返回双向别名表；多组相连时做传递闭包。
pub fn parse_dual_numbers_text(text: &str) -> HashMap<String, Vec<String>> {
    let mut pairs: HashMap<String, HashSet<String>> = HashMap::new();
    for line in split_lines(text) {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line
            .split('\t')
            .map(str::trim)
            .filter(|part| !part.is_empty());
        let (Some(left), Some(right)) = (parts.next(), parts.next()) else {
            continue;
        };
        if parts.next().is_some() {
            continue;
        }
        let left = normalize_online_compare_train_code(left);
        let right = normalize_online_compare_train_code(right);
        if left.is_empty() || right.is_empty() || left == right {
            continue;
        }
        pairs.entry(left.clone()).or_default().insert(right.clone());
        pairs.entry(right).or_default().insert(left);
    }

    let mut aliases = HashMap::new();
    for code in pairs.keys() {
        let mut seen = HashSet::new();
        let mut stack = vec![code.clone()];
        while let Some(current) = stack.pop() {
            if !seen.insert(current.clone()) {
                continue;
            }
            if let Some(next) = pairs.get(&current) {
                for alias in next {
                    if !seen.contains(alias) {
                        stack.push(alias.clone());
                    }
                }
            }
        }
        seen.remove(code);
        if seen.is_empty() {
            continue;
        }
        let mut group = seen.into_iter().collect::<Vec<_>>();
        group.sort();
        aliases.insert(code.clone(), group);
    }
    aliases
}

/// 查询某个车次的别名；未登记时返回空切片。
pub fn dual_number_aliases<'a>(
    aliases: &'a HashMap<String, Vec<String>>,
    code: &str,
) -> &'a [String] {
    let code = normalize_online_compare_train_code(code);
    aliases.get(&code).map(Vec::as_slice).unwrap_or(&[])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bidirectional_pairs_and_ignores_headers() {
        let aliases =
            parse_dual_numbers_text("说明行\r\n\r\nV229\tV232\r\nC15\tC18\r\nC18\tC19\r\n");

        assert_eq!(aliases["V229"], vec!["V232".to_string()]);
        assert_eq!(aliases["V232"], vec!["V229".to_string()]);
        assert_eq!(aliases["C15"], vec!["C18".to_string(), "C19".to_string()]);
        assert_eq!(aliases["C19"], vec!["C15".to_string(), "C18".to_string()]);
        assert_eq!(
            dual_number_aliases(&aliases, "v232"),
            vec!["V229".to_string()]
        );
        assert!(dual_number_aliases(&aliases, "G1").is_empty());
    }
}
