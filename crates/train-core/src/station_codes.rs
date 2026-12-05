//! 站名与 12306 电报码：`station_name.js` 是唯一来源，站名保持展示用原名。

use std::collections::{BTreeMap, HashMap};

/// 去掉空白与方括号，保留展示用站名；与 TypeScript `normalizeStationName` 一致。
pub fn normalize_station_name(raw: &str) -> String {
    raw.chars()
        .filter(|ch| !ch.is_whitespace() && *ch != '[' && *ch != ']')
        .collect::<String>()
        .trim()
        .to_string()
}

/// 解析路路通 `station_name.js`：`@拼音|中文名|电报码|...`。
///
/// 同一站名只保留第一条，电报码必须是 3 位大写字母。
pub fn parse_station_name_index(text: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for entry in text.split('@').skip(1) {
        let parts: Vec<&str> = entry.split('|').collect();
        if parts.len() < 3 {
            continue;
        }
        let name = normalize_station_name(parts[1]);
        let code = parts[2].trim().to_uppercase();
        if name.is_empty() || !is_telecode(&code) {
            continue;
        }
        map.entry(name).or_insert(code);
    }
    map
}

/// 解析路路通 `station_name.js` 的城市字段：`城市 → 车站列表`。
///
/// 字段 7 是 12306 的城市名（如上海虹桥属于上海）；缺失时跳过该站。
/// 城市内以同名车站优先，其余保持站名表原顺序。
pub fn parse_station_city_index(text: &str) -> BTreeMap<String, Vec<String>> {
    let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for entry in text.split('@').skip(1) {
        let parts: Vec<&str> = entry.split('|').collect();
        if parts.len() < 8 {
            continue;
        }
        let station = normalize_station_name(parts[1]);
        let city = normalize_station_name(parts[7]);
        if station.is_empty() || city.is_empty() {
            continue;
        }
        let stations = map.entry(city).or_default();
        if !stations.contains(&station) {
            stations.push(station);
        }
    }
    for (city, stations) in map.iter_mut() {
        if let Some(index) = stations.iter().position(|station| station == city) {
            stations.remove(index);
            stations.insert(0, city.clone());
        }
    }
    map
}

pub fn is_telecode(value: &str) -> bool {
    value.chars().count() == 3
        && value
            .chars()
            .all(|ch| ch.is_ascii_uppercase() && ch.is_ascii_alphabetic())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_first_station_entry_and_normalizes_name() {
        let text = "var station_names = '@bjn|北 京[南]|VNP|beijingnan|北京南|1@shh|上海虹桥|AOH|...@bad|坏站|AB|...'";
        let stations = parse_station_name_index(text);
        assert_eq!(stations.get("北京南"), Some(&"VNP".to_string()));
        assert_eq!(stations.get("上海虹桥"), Some(&"AOH".to_string()));
        assert!(!stations.contains_key("坏站"));
    }

    #[test]
    fn keeps_first_duplicate_and_skips_short_entries() {
        let text = "@a|甲站|ABC@b|甲站|XYZ@c|乙站@d|丙站|abc";
        let stations = parse_station_name_index(text);
        assert_eq!(stations.len(), 2);
        assert_eq!(stations.get("甲站"), Some(&"ABC".to_string()));
        assert_eq!(stations.get("丙站"), Some(&"ABC".to_string()));
    }

    #[test]
    fn groups_stations_by_city_with_same_name_first() {
        let text = "@aoh|上海虹桥|AOH|shanghaihongqiao|shhq|2|0712|上海\
@shh|上海|SHH|shanghai|sh|1|0712|上海\
@bjn|北京南|VNP|beijingnan|bjn|1|0357|北京";
        let cities = parse_station_city_index(text);
        assert_eq!(
            cities.get("上海"),
            Some(&vec!["上海".to_string(), "上海虹桥".to_string()])
        );
        assert_eq!(cities.get("北京"), Some(&vec!["北京南".to_string()]));
    }
}
