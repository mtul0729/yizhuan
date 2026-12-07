use std::collections::{HashMap, HashSet};

use crate::text::split_lines;
use crate::types::{CityLink, CityLinkSource, Timetable};

/// 同城接驳关系：显式表格 + 站名前缀 + 距离估算。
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
    let mut official_pairs: HashSet<String> = HashSet::new();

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
        official_pairs.insert(key);
    }

    // 自动同城：首两字相同的站名分组；互为前缀且后缀合法；有坐标时 ≤35km。
    let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
    let mut group_index: HashMap<String, usize> = HashMap::new();
    for id in 0..data.stations.len() {
        let name = &data.stations[id].name;
        let chars: Vec<char> = name.chars().collect();
        if chars.len() < 2 {
            continue;
        }
        let key: String = chars[..2].iter().collect();
        if let Some(&position) = group_index.get(&key) {
            groups[position].1.push(id);
        } else {
            let position = groups.len();
            groups.push((key.clone(), vec![id]));
            group_index.insert(key, position);
        }
    }

    for (_, list) in groups {
        if list.len() < 2 {
            continue;
        }
        for i in 0..list.len() {
            for j in (i + 1)..list.len() {
                let ia = list[i];
                let ib = list[j];
                let (a_name, a_has_coord, a_lon, a_lat) = {
                    let station = &data.stations[ia];
                    (
                        station.name.clone(),
                        station.has_coord,
                        station.lon,
                        station.lat,
                    )
                };
                let (b_name, b_has_coord, b_lon, b_lat) = {
                    let station = &data.stations[ib];
                    (
                        station.name.clone(),
                        station.has_coord,
                        station.lon,
                        station.lat,
                    )
                };
                let key = pair_key(&a_name, &b_name);
                if excluded.contains(&key)
                    || explicit_pairs.contains(&key)
                    || official_pairs.contains(&key)
                {
                    continue;
                }
                if !is_prefix_pair(&a_name, &b_name) {
                    continue;
                }
                // 显式表是权威来源；这里只兜底未来/未知站对。
                // 没有有效坐标就不自动配对：公开包不含经纬度，若继续按前缀
                // 兜底会把“清河/清河城”“西平西/西平”之类不同城市误连起来。
                if !a_has_coord || !b_has_coord {
                    continue;
                }
                let km = haversine(a_lon, a_lat, b_lon, b_lat);
                // 经纬度被错误复用（距离≈0）或距离过远，都不适合同城接驳。
                if !(0.3..=35.0).contains(&km) {
                    continue;
                }
                // 公路距离=球面距离×1.25，城市有效车速 30km/h，+9 分钟进出站。
                let minutes = js_round(km * 1.25 / 30.0 * 60.0 + 9.0).clamp(15, 110);
                add_link(
                    data,
                    ia,
                    ib,
                    minutes,
                    CityLinkSource::Auto,
                    checked_at,
                    &data_version,
                );
            }
        }
    }
}

fn pair_key(a: &str, b: &str) -> String {
    if a <= b {
        format!("{a}\u{1}{b}")
    } else {
        format!("{b}\u{1}{a}")
    }
}

fn is_prefix_pair(a: &str, b: &str) -> bool {
    let (short, long) = if a.chars().count() <= b.chars().count() {
        (a, b)
    } else {
        (b, a)
    };
    if !long.starts_with(short) {
        return false;
    }
    let short_len = short.chars().count();
    let diff = long.chars().count() - short_len;
    if diff == 0 || diff > 3 {
        return false;
    }
    let suffix: String = long.chars().skip(short_len).collect();
    matches!(
        suffix.as_str(),
        "东" | "西"
            | "南"
            | "北"
            | "东站"
            | "西站"
            | "南站"
            | "北站"
            | "机场"
            | "新区"
            | "港"
            | "城"
            | "东广场"
            | "西广场"
    )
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

fn js_round(value: f64) -> i32 {
    (value + 0.5).floor() as i32
}

pub(crate) fn haversine(lon1: f64, lat1: f64, lon2: f64, lat2: f64) -> f64 {
    let r = 6371.0;
    let d_lat = (lat2 - lat1) * std::f64::consts::PI / 180.0;
    let d_lon = (lon2 - lon1) * std::f64::consts::PI / 180.0;
    let a = (d_lat / 2.0).sin() * (d_lat / 2.0).sin()
        + (lat1 * std::f64::consts::PI / 180.0).cos()
            * (lat2 * std::f64::consts::PI / 180.0).cos()
            * (d_lon / 2.0).sin()
            * (d_lon / 2.0).sin();
    2.0 * r * a.sqrt().min(1.0).asin()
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
    fn auto_links_follow_prefix_and_distance_rules() {
        let mut data = Timetable::default();
        let near_a = data.new_station("近站");
        let near_b = data.new_station("近站东");
        data.stations[near_a].has_coord = true;
        data.stations[near_a].lon = 116.4;
        data.stations[near_a].lat = 39.9;
        data.stations[near_b].has_coord = true;
        data.stations[near_b].lon = 116.5;
        data.stations[near_b].lat = 39.9;

        let no_coord_a = data.new_station("无坐标");
        let no_coord_b = data.new_station("无坐标东");

        let far_a = data.new_station("远距");
        let far_b = data.new_station("远距东");
        data.stations[far_a].has_coord = true;
        data.stations[far_a].lon = 116.4;
        data.stations[far_a].lat = 39.9;
        data.stations[far_b].has_coord = true;
        data.stations[far_b].lon = 120.4;
        data.stations[far_b].lat = 39.9;

        let same_a = data.new_station("重叠");
        let same_b = data.new_station("重叠东");
        data.stations[same_a].has_coord = true;
        data.stations[same_a].lon = 116.4;
        data.stations[same_a].lat = 39.9;
        data.stations[same_b].has_coord = true;
        data.stations[same_b].lon = 116.4;
        data.stations[same_b].lat = 39.9;

        build(&mut data, "", "", "", "", "2026-11-30T00:00:00Z");

        let near = find_link(&data, near_a, near_b).expect("近距站对应有自动接驳");
        assert_eq!(near.source, CityLinkSource::Auto);
        assert!((15..=110).contains(&near.minutes));
        assert_eq!(
            find_link(&data, near_b, near_a).map(|link| link.minutes),
            Some(near.minutes)
        );

        assert!(find_link(&data, no_coord_a, no_coord_b).is_none());
        assert!(find_link(&data, same_a, same_b).is_none());
        assert!(find_link(&data, far_a, far_b).is_none());
    }
}
