/// 把文本按行切开，兼容 UTF-8 BOM / CRLF / LF / CR。
pub fn split_lines(text: &str) -> Vec<String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .split('\n')
        .map(ToOwned::to_owned)
        .collect()
}

/// "HH:mm" → 当日分钟数；非法返回 None。
pub fn parse_hm(value: &str) -> Option<i32> {
    let value = value.trim();
    let (hour, minute) = value.split_once(':')?;
    if hour.is_empty()
        || minute.is_empty()
        || !hour.chars().all(|c| c.is_ascii_digit())
        || !minute.chars().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let hour = hour.parse::<i32>().ok()?;
    let minute = minute.parse::<i32>().ok()?;
    if hour < 0 || minute < 0 {
        return None;
    }
    Some(hour * 60 + minute)
}

/// 绝对分钟 → "HH:mm"（对 1440 取模）。
pub fn format_hm(minutes: i32) -> String {
    let value = minutes.rem_euclid(1440);
    format!("{:02}:{:02}", value / 60, value % 60)
}

/// 带跨天标注：day 差 1 → 次日，≥2 → 第 N 天。
pub fn format_hm_with_day(minutes: i32, base_day: i32) -> String {
    let day = minutes.div_euclid(1440) - base_day;
    let hm = format_hm(minutes);
    if day <= 0 {
        hm
    } else if day == 1 {
        format!("次日{hm}")
    } else {
        format!("第{}天{hm}", day + 1)
    }
}

/// 分钟数 → “N小时M分钟”；负数按 0 处理。
pub fn format_duration(minutes: i32) -> String {
    let minutes = minutes.max(0);
    let hours = minutes / 60;
    let rest = minutes % 60;
    if hours == 0 {
        format!("{rest}分钟")
    } else {
        format!("{hours}小时{rest}分钟")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_formats_clock_values() {
        assert_eq!(parse_hm("06:30"), Some(390));
        assert_eq!(parse_hm(" 6:05 "), Some(365));
        assert_eq!(parse_hm("06:30:00"), None);
        assert_eq!(parse_hm("6点"), None);
        assert_eq!(format_hm(390), "06:30");
        assert_eq!(format_hm(1440 + 5), "00:05");
        assert_eq!(format_hm_with_day(1440 + 5, 0), "次日00:05");
        assert_eq!(format_hm_with_day(2 * 1440 + 5, 0), "第3天00:05");
    }

    #[test]
    fn splits_bom_and_mixed_line_endings() {
        assert_eq!(split_lines("\u{feff}a\r\nb\rc\n"), vec!["a", "b", "c", ""]);
    }

    #[test]
    fn formats_durations() {
        assert_eq!(format_duration(0), "0分钟");
        assert_eq!(format_duration(59), "59分钟");
        assert_eq!(format_duration(60), "1小时0分钟");
        assert_eq!(format_duration(125), "2小时5分钟");
        assert_eq!(format_duration(-5), "0分钟");
    }
}
