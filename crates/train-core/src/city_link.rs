use std::collections::HashSet;

use crate::text::split_lines;
use crate::types::{CityLink, CityLinkSource, Timetable};

/// 同城接驳关系：显式表格。
///
/// 文件内容由调用方读取后传入，核心本身不访问文件系统。
pub fn build(
    data: &mut Timetable,
    excluded_text: &str,
    local_text: &str,
    public_text: &str,
    official_text: &str,
    checked_at: &str,
) {
    let data_version = data.data_version.clone();
    let mut excluded: HashSet<String> = HashSet::new();
    let mut explicit_pairs: HashSet<String> = HashSet::new();

    for line in split_lines(excluded_text) {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() < 2 {
            continue;
        }
        let a = parts[0].trim();
        let b = parts[1].trim();
        if a.is_empty() || b.is_empty() {
            continue;
        }
        excluded.insert(pair_key(a, b));
    }

    for line in split_lines(local_text) {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() < 3 {
            continue;
        }
        let a = parts[0].trim();
        let b = parts[1].trim();
        let Some(minutes) = parse_positive_minutes(parts[2]) else {
            continue;
        };
        let key = pair_key(a, b);
        if excluded.contains(&key) {
            continue;
        }
        let (Some(ia), Some(ib)) = (data.find_station(a), data.find_station(b)) else {
            continue;
        };
        if ia == ib {
            continue;
        }
        add_link(
            data,
            ia,
            ib,
            minutes,
            CityLinkSource::Local,
            checked_at,
            &data_version,
        );
        explicit_pairs.insert(key);
    }

    // 公开知识表是完整本地表的子集；完整表优先，公开表只补缺。
    for line in split_lines(public_text) {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() < 3 {
            continue;
        }
        let a = parts[0].trim();
        let b = parts[1].trim();
        let Some(minutes) = parse_positive_minutes(parts[2]) else {
            continue;
        };
        let key = pair_key(a, b);
        if excluded.contains(&key) || explicit_pairs.contains(&key) {
            continue;
        }
        let (Some(ia), Some(ib)) = (data.find_station(a), data.find_station(b)) else {
            continue;
        };
        if ia == ib {
            continue;
        }
        add_link(
            data,
            ia,
            ib,
            minutes,
            CityLinkSource::LocalPublic,
            checked_at,
            &data_version,
        );
        explicit_pairs.insert(key);
    }

    // 12306 官方同城换乘时间：只补本地表没有的站对，且不覆盖人工排除项。
    // relay_time 是保守下限（常见 90 分钟，郑州相关 240 分钟），因此排在本地表之后。
    for line in split_lines(official_text) {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() < 3 || parts[0].trim().starts_with('#') {
            continue;
        }
        let a = parts[0].trim();
        let b = parts[1].trim();
        if a.is_empty() || b.is_empty() {
            continue;
        }
        let Some(minutes) = parse_positive_minutes(parts[2]) else {
            continue;
        };
        let key = pair_key(a, b);
        if excluded.contains(&key) || explicit_pairs.contains(&key) {
            continue;
        }
        let (Some(ia), Some(ib)) = (data.find_station(a), data.find_station(b)) else {
            continue;
        };
        if ia == ib {
            continue;
        }
        add_link(
            data,
            ia,
            ib,
            minutes,
            CityLinkSource::Official,
            checked_at,
            &data_version,
        );
    }
}

fn pair_key(a: &str, b: &str) -> String {
    if a <= b {
        format!("{a}\u{1}{b}")
    } else {
        format!("{b}\u{1}{a}")
    }
}

fn add_link(
    data: &mut Timetable,
    a: usize,
    b: usize,
    minutes: i32,
    source: CityLinkSource,
    checked_at: &str,
    data_version: &str,
) {
    if a >= data.stations.len() || b >= data.stations.len() || a == b {
        return;
    }
    if data.stations[a].links.iter().any(|link| link.to == b) {
        return;
    }
    data.stations[a]
        .links
        .push(CityLink::new(b, minutes, source, checked_at, data_version));
    if data.stations[b].links.iter().any(|link| link.to == a) {
        return;
    }
    data.stations[b]
        .links
        .push(CityLink::new(a, minutes, source, checked_at, data_version));
}

/// JavaScript `parseIntStrict` + “必须为正整数”的等价实现。
fn parse_positive_minutes(value: &str) -> Option<i32> {
    let text = value.trim();
    if text.is_empty() {
        return None;
    }
    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    if digits.is_empty() || !digits.chars().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    let value = text.parse::<i64>().ok()?;
    if negative || value <= 0 {
        return None;
    }
    i32::try_from(value).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find_link(data: &Timetable, from: usize, to: usize) -> Option<&CityLink> {
        data.stations[from].links.iter().find(|link| link.to == to)
    }

    #[test]
    fn local_official_and_excluded_precedence() {
        let mut data = Timetable::default();
        let test = data.new_station("测试");
        let test_east = data.new_station("测试东");
        let sample = data.new_station("示例");
        let sample_east = data.new_station("示例东");
        let official_a = data.new_station("官方");
        let official_b = data.new_station("官方东");
        let excluded_a = data.new_station("排除");
        let excluded_b = data.new_station("排除东");

        build(
            &mut data,
            "示例\t示例东\n排除\t排除东\n",
            "测试\t测试东\t20\n排除\t排除东\t20\n",
            "",
            "测试\t测试东\t90\n官方\t官方东\t90\n示例\t示例东\t90\n排除\t排除东\t90\n",
            "2026-11-30T00:00:00Z",
        );

        let local = find_link(&data, test, test_east).expect("本地表应生成接驳边");
        assert_eq!(local.minutes, 20);
        assert_eq!(local.source, CityLinkSource::Local);
        assert_eq!(
            find_link(&data, test_east, test).map(|link| link.minutes),
            Some(20)
        );

        let official = find_link(&data, official_a, official_b).expect("官方表应补缺");
        assert_eq!(official.minutes, 90);
        assert_eq!(official.source, CityLinkSource::Official);

        assert!(find_link(&data, sample, sample_east).is_none());
        assert!(find_link(&data, sample_east, sample).is_none());

        assert!(
            find_link(&data, excluded_a, excluded_b).is_none(),
            "人工排除必须压过完整本地表"
        );
    }

    #[test]
    fn unlisted_prefix_pairs_do_not_get_auto_links() {
        let mut data = Timetable::default();
        let prefix_a = data.new_station("近站");
        let prefix_b = data.new_station("近站东");

        build(&mut data, "", "", "", "", "2026-11-30T00:00:00Z");

        assert!(find_link(&data, prefix_a, prefix_b).is_none());
        assert!(find_link(&data, prefix_b, prefix_a).is_none());
    }
}
