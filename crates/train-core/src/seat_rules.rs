use std::collections::HashSet;

use crate::text::split_lines;

/// 普速列车卧铺构成判定：黑名单 > 白名单 > 前缀。
#[derive(Debug, Clone)]
pub struct SeatRules {
    pub all_sleeper_prefixes: Vec<String>,
    pub all_sleeper_white: HashSet<String>,
    pub all_sleeper_black: HashSet<String>,
    pub soft_only: HashSet<String>,
}

impl SeatRules {
    /// 从规则文本解析；没有任何已识别配置时套用内置默认值。
    pub fn from_text(text: &str) -> Self {
        let mut rules = Self {
            all_sleeper_prefixes: Vec::new(),
            all_sleeper_white: HashSet::new(),
            all_sleeper_black: HashSet::new(),
            soft_only: HashSet::new(),
        };
        let mut has_config = false;
        for line in split_lines(text) {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let eq = line.find('=');
            let (key, value) = match eq {
                Some(index) if index > 0 => (&line[..index], &line[index + 1..]),
                _ => (line, ""),
            };
            let key = key.trim();
            let items = split_codes(value);
            match key {
                "全卧铺前缀" => {
                    has_config = true;
                    rules.all_sleeper_prefixes = items;
                }
                "全卧铺白名单" => {
                    has_config = true;
                    rules.all_sleeper_white = items.into_iter().collect();
                }
                "全卧铺黑名单" => {
                    has_config = true;
                    rules.all_sleeper_black = items.into_iter().collect();
                }
                "全软卧" => {
                    has_config = true;
                    rules.soft_only = items.into_iter().collect();
                }
                _ => {}
            }
        }
        if !has_config {
            rules.apply_defaults();
        }
        rules
    }

    fn apply_defaults(&mut self) {
        self.all_sleeper_prefixes = ["Z", "Y", "K3", "K4", "K5", "K9"]
            .into_iter()
            .map(String::from)
            .collect();
        self.all_sleeper_white = [
            "K53", "K54", "K601", "K602", "K95", "K96", "T109", "T110", "T65", "T66", "T215",
            "T216", "D311", "D312", "D313", "D314", "D321", "D322",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        self.all_sleeper_black = [
            "Z10", "Z20", "Z28", "Z38", "Z40", "Z50", "Z60", "Z70", "Z80", "Z100", "Z158", "Z164",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        self.soft_only = HashSet::new();
    }

    /// 规范化为“字母+数字”，去 `/` 后缀。
    pub fn normalize_code(code: &str) -> String {
        if code.is_empty() {
            return String::new();
        }
        let upper = code.trim().to_uppercase();
        match upper.find('/') {
            Some(index) if index > 0 => upper[..index].to_string(),
            _ => upper,
        }
    }

    pub fn is_all_sleeper(&self, code: &str) -> bool {
        let code = Self::normalize_code(code);
        if code.is_empty() {
            return false;
        }
        if self.all_sleeper_black.contains(&code) {
            return false;
        }
        if self.all_sleeper_white.contains(&code) {
            return true;
        }
        self.all_sleeper_prefixes
            .iter()
            .any(|prefix| !prefix.is_empty() && code.starts_with(prefix))
    }

    pub fn is_soft_only(&self, code: &str) -> bool {
        let code = Self::normalize_code(code);
        !code.is_empty() && self.soft_only.contains(&code)
    }
}

impl Default for SeatRules {
    fn default() -> Self {
        Self::from_text("")
    }
}

fn split_codes(value: &str) -> Vec<String> {
    let mut items = Vec::new();
    let mut current = String::new();
    for ch in value.chars() {
        if ch == ',' || ch == '，' || ch == '、' || ch == ';' || ch == '；' || ch.is_whitespace()
        {
            if !current.is_empty() {
                items.push(std::mem::take(&mut current));
            }
        } else {
            current.push(ch);
        }
    }
    if !current.is_empty() {
        items.push(current);
    }
    items
        .into_iter()
        .map(|item| item.trim().to_uppercase())
        .filter(|item| !item.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_text_applies_builtin_defaults() {
        let rules = SeatRules::from_text("");
        assert_eq!(
            rules.all_sleeper_prefixes,
            ["Z", "Y", "K3", "K4", "K5", "K9"]
        );
        assert!(rules.all_sleeper_white.contains("K53"));
        assert!(rules.all_sleeper_black.contains("Z10"));
        assert!(rules.soft_only.is_empty());
    }

    #[test]
    fn precedence_is_black_then_white_then_prefix() {
        let rules = SeatRules::from_text(
            "全卧铺前缀=Z,K3\n\
             全卧铺白名单=K301\n\
             全卧铺黑名单=Z1\n\
             全软卧=Z5\n",
        );
        assert!(!rules.is_all_sleeper("Z1"));
        assert!(rules.is_all_sleeper("Z2"));
        assert!(rules.is_all_sleeper("K301"));
        assert!(rules.is_all_sleeper("K302"));
        assert!(!rules.is_all_sleeper("G1"));
        assert!(rules.is_soft_only("z5"));
        assert!(rules.is_soft_only("Z5/6"));
        assert!(!rules.is_soft_only("Z6"));
    }

    #[test]
    fn normalizes_train_codes() {
        assert_eq!(SeatRules::normalize_code(" k53/2 "), "K53");
        assert_eq!(SeatRules::normalize_code("g1"), "G1");
        assert_eq!(SeatRules::normalize_code("/G1"), "/G1");
        assert_eq!(SeatRules::normalize_code(""), "");
    }
}
