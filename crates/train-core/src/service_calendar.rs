/// 双编号 / 日期变体归一为 12306 基本车次号。
///
/// 与 TypeScript `ServiceCalendar.baseCode` 一致：去 `/` 与 `[...]` 后缀，
/// 去掉末尾的 `B`–`Z` 日期变体字母，纯数字车次加 `N` 前缀。
pub fn base_code(raw: &str) -> String {
    let mut code = raw.trim().to_uppercase();
    if let Some(index) = code.find('/') {
        code.truncate(index);
    }
    if let Some(index) = code.find('[') {
        code.truncate(index);
    }
    let last = code.chars().last();
    if code.chars().count() > 1 && last.is_some_and(|ch| ('B'..='Z').contains(&ch)) {
        code.pop();
    }
    if code.chars().next().is_some_and(|ch| ch.is_ascii_digit()) {
        code.insert(0, 'N');
    }
    code.trim().to_string()
}

/// 车次实例键；同一显示车次在不同服务日是不同实例。
pub fn schedule_key(raw: &str, service_date: &str) -> String {
    let code = base_code(raw);
    if code.is_empty() {
        return String::new();
    }
    if service_date.is_empty() {
        code
    } else {
        format!("{service_date}:{code}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_variant_and_numeric_codes() {
        assert_eq!(base_code("G1A"), "G1A");
        assert_eq!(base_code("G1B"), "G1");
        assert_eq!(base_code("g1/2"), "G1");
        assert_eq!(base_code("G1[2]"), "G1");
        assert_eq!(base_code("1461"), "N1461");
        assert_eq!(base_code("G1Z"), "G1");
        assert_eq!(base_code("A"), "A");
        assert_eq!(base_code(""), "");
    }

    #[test]
    fn builds_schedule_keys_per_service_date() {
        assert_eq!(schedule_key("G1B", "2026-11-26"), "2026-11-26:G1");
        assert_eq!(schedule_key("G1B", ""), "G1");
        assert_eq!(schedule_key("", "2026-11-26"), "");
    }
}
