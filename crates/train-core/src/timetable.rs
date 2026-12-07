use std::collections::HashMap;

use crate::text::{parse_hm, split_lines};
use crate::types::{Stop, Timetable, Train};

type TrainGroupKey = (String, Vec<(usize, i32, i32)>);

struct RawStops<'a> {
    stations: &'a [usize],
    arrive: &'a [i32],
    depart: &'a [i32],
}

impl Timetable {
    /// 解析手工补充站名；补充站进入站全集，最终展示顺序按站名排序。
    pub fn parse_station_list(&mut self, text: &str) {
        for line in split_lines(text) {
            let name = line.trim();
            if name.is_empty() || name.starts_with('#') {
                continue;
            }
            let id = self.new_station(name);
            self.push_display_order(id);
        }
    }

    /// 解析经纬度。占位坐标和越界值按无坐标处理。
    ///
    /// 经纬度只是已知站的属性：未知站名直接忽略，不能扩大站全集。
    pub fn parse_coordinates(&mut self, text: &str) {
        for line in split_lines(text) {
            let Some((name, coord)) = line.split_once('\t') else {
                continue;
            };
            let name = name.trim();
            if name.is_empty() || name == "火车站名" {
                continue;
            }
            let Some((lon, lat)) = coord.trim().split_once(',') else {
                continue;
            };
            let (Ok(lon), Ok(lat)) = (lon.parse::<f64>(), lat.parse::<f64>()) else {
                continue;
            };
            if !is_valid_coordinate(lon, lat) {
                continue;
            }
            let Some(id) = self.find_station(name) else {
                continue;
            };
            let station = &mut self.stations[id];
            station.lon = lon;
            station.lat = lat;
            station.has_coord = true;
        }
    }

    /// 解析站台信息；首列车次、次列站名、第三列站台号。
    pub fn parse_platforms(&mut self, text: &str) {
        for line in split_lines(text) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() < 3 {
                continue;
            }
            let key = format!("{}\t{}", parts[0].trim().to_uppercase(), parts[1].trim());
            self.platforms
                .entry(key)
                .or_insert_with(|| parts[2].trim().to_string());
        }
    }

    /// 站台号：先按完整车次查，日期变体车再按基本号回退。
    pub fn platform(&self, code: &str, station_id: usize) -> String {
        if code.is_empty() || station_id >= self.stations.len() {
            return String::new();
        }
        let name = self.stations[station_id].name.as_str();
        let key = format!("{}\t{name}", code.to_uppercase());
        if let Some(value) = self.platforms.get(&key) {
            return value.clone();
        }
        let mut base: String = code.to_uppercase();
        if base.chars().count() > 2
            && base
                .chars()
                .last()
                .is_some_and(|ch| ch.is_ascii_alphabetic())
        {
            base.pop();
            if let Some(value) = self.platforms.get(&format!("{base}\t{name}")) {
                return value.clone();
            }
        }
        String::new()
    }

    /// 完成载入：双编号归组，并按站名显式排序展示顺序，排除项不进入。
    pub fn finish_load(&mut self) {
        self.assign_groups();
        let mut ids: Vec<usize> = (0..self.stations.len())
            .filter(|id| !self.is_excluded(*id))
            .collect();
        ids.sort_by(|a, b| self.station_name(*a).cmp(self.station_name(*b)));
        self.display_order = ids;
    }

    /// 解析一份时刻表文本。`service_date` 非空时优先于文件头；
    /// `offset_minutes` 用于日期化快照平移到查询日时间轴。
    pub fn parse_text(&mut self, text: &str, service_date: &str, offset_minutes: i32) {
        let lines = split_lines(text);
        let mut header_date = String::new();
        for line in &lines {
            if line.is_empty() || line.contains('\t') {
                continue;
            }
            if let Some(value) = line.strip_prefix("离线数据版本：") {
                self.data_version = value.trim().to_string();
            } else if let Some(value) = line.strip_prefix("开行日期：") {
                header_date = normalize_service_date(value);
            }
        }
        let effective_date = if service_date.is_empty() {
            header_date.clone()
        } else {
            service_date.to_string()
        };
        if service_date.is_empty() && !header_date.is_empty() && self.service_date.is_empty() {
            self.service_date = header_date;
        }

        let mut code: Option<String> = None;
        let mut stations: Vec<usize> = Vec::new();
        let mut arrive: Vec<i32> = Vec::new();
        let mut depart: Vec<i32> = Vec::new();
        let mut current_cancelled = false;
        let mut next_cancelled = false;
        let mut current_train_no = String::new();
        let mut next_train_no = String::new();
        let mut skipped_stops = 0usize;
        let mut orphan_stops = 0usize;

        for line in &lines {
            if line.is_empty() {
                continue;
            }
            let trimmed = line.trim();
            if trimmed == "@cancelled" {
                next_cancelled = true;
                continue;
            }
            if is_train_no_metadata(trimmed) {
                next_train_no = snapshot_train_no(trimmed);
                continue;
            }
            if line.contains('\t') {
                if code.is_none() {
                    orphan_stops += 1;
                    continue;
                }
                let parts: Vec<&str> = line.split('\t').collect();
                if parts.len() < 3 {
                    skipped_stops += 1;
                    continue;
                }
                let name = parts[0].trim();
                let Some(arr) = parse_hm(parts[1]) else {
                    skipped_stops += 1;
                    continue;
                };
                let Some(dep) = parse_hm(parts[2]) else {
                    skipped_stops += 1;
                    continue;
                };
                if name.is_empty() {
                    skipped_stops += 1;
                    continue;
                }
                let station = self.new_station(name);
                stations.push(station);
                arrive.push(arr);
                depart.push(dep);
                continue;
            }

            if !is_train_code(trimmed) {
                continue;
            }

            if let Some(previous) = code.take()
                && stations.len() >= 2
            {
                self.flush_train(
                    previous,
                    RawStops {
                        stations: &stations,
                        arrive: &arrive,
                        depart: &depart,
                    },
                    &effective_date,
                    offset_minutes,
                    current_cancelled,
                    &current_train_no,
                );
            }
            stations.clear();
            arrive.clear();
            depart.clear();
            current_cancelled = next_cancelled;
            next_cancelled = false;
            current_train_no = std::mem::take(&mut next_train_no);
            code = Some(trimmed.to_uppercase());
        }

        if let Some(previous) = code
            && stations.len() >= 2
        {
            self.flush_train(
                previous,
                RawStops {
                    stations: &stations,
                    arrive: &arrive,
                    depart: &depart,
                },
                &effective_date,
                offset_minutes,
                current_cancelled,
                &current_train_no,
            );
        }

        if skipped_stops > 0 {
            self.warnings.push(format!(
                "列车时刻表有 {skipped_stops} 行停靠站格式不完整，已跳过。"
            ));
        }
        if orphan_stops > 0 {
            self.warnings.push(format!(
                "列车时刻表有 {orphan_stops} 行停靠站没有所属车次，已跳过。"
            ));
        }
    }

    fn flush_train(
        &mut self,
        code: String,
        raw: RawStops<'_>,
        service_date: &str,
        offset_minutes: i32,
        cancelled: bool,
        train_no: &str,
    ) {
        let count = raw.stations.len();
        if count < 2 {
            return;
        }

        let mut arr_abs = vec![0i32; count];
        let mut dep_abs = vec![0i32; count];
        let dwell0 = (raw.depart[0] - raw.arrive[0]).rem_euclid(1440);
        arr_abs[0] = raw.arrive[0];
        dep_abs[0] = raw.arrive[0] + dwell0;
        for i in 1..count {
            let travel = (raw.arrive[i] - raw.depart[i - 1]).rem_euclid(1440);
            let dwell = (raw.depart[i] - raw.arrive[i]).rem_euclid(1440);
            arr_abs[i] = dep_abs[i - 1] + travel;
            dep_abs[i] = arr_abs[i] + dwell;
        }
        if offset_minutes != 0 {
            for i in 0..count {
                arr_abs[i] += offset_minutes;
                dep_abs[i] += offset_minutes;
            }
        }

        let mut stops: Vec<Stop> = Vec::with_capacity(count);
        for i in 0..count {
            if stops.last().map(|stop| stop.station) == Some(raw.stations[i]) {
                continue;
            }
            stops.push(Stop {
                station: raw.stations[i],
                arr: arr_abs[i],
                dep: dep_abs[i],
            });
        }
        if stops.len() < 2 {
            return;
        }
        for stop in &stops {
            self.served.insert(stop.station);
        }

        let type_char = code
            .chars()
            .next()
            .filter(|c| c.is_ascii_alphabetic())
            .map(|c| c.to_ascii_uppercase())
            .unwrap_or('N');
        let (number_value, tail) = train_number(&code);
        let schedule_key = if service_date.is_empty() {
            String::new()
        } else {
            format!("{service_date}:{code}")
        };

        self.trains.push(Train {
            code,
            type_char,
            stops,
            number_value,
            tail,
            service_date: service_date.to_string(),
            schedule_key,
            train_no: train_no.to_string(),
            cancelled,
            group_id: 0,
        });
    }

    pub(crate) fn assign_groups(&mut self) {
        let mut groups: HashMap<TrainGroupKey, usize> = HashMap::new();
        for train in &mut self.trains {
            let key: Vec<(usize, i32, i32)> = train
                .stops
                .iter()
                .map(|stop| (stop.station, stop.arr, stop.dep))
                .collect();
            let next = groups.len();
            let group = *groups
                .entry((train.service_date.clone(), key))
                .or_insert(next);
            train.group_id = group;
        }
    }
}

/// 经纬度合法性：占位坐标和越界值视为无坐标。
pub fn is_valid_coordinate(lon: f64, lat: f64) -> bool {
    if !lon.is_finite() || !lat.is_finite() {
        return false;
    }
    if (lon - 97.391_108_850_148_2).abs() < 1e-9 && (lat - 37.321_127_677_461_4).abs() < 1e-9 {
        return false;
    }
    (73.0..=135.0).contains(&lon) && (18.0..=54.0).contains(&lat)
}

/// 时刻表头里的 `2026/11/26` 或 `2026-11-26` 统一成 ISO。
pub fn normalize_service_date(text: &str) -> String {
    let value = text.trim();
    let parts = if value.contains('/') {
        if value.contains('-') {
            return String::new();
        }
        parse_date_parts(value, '/', true)
    } else {
        parse_date_parts(value, '-', false)
    };
    let Some((year, month, day)) = parts else {
        return String::new();
    };
    if year < 1 || !valid_date(year, month, day) {
        return String::new();
    }
    format!("{year:04}-{month:02}-{day:02}")
}

/// 斜杠格式允许 1–2 位月/日；ISO 格式必须严格为 `YYYY-MM-DD`。
fn parse_date_parts(value: &str, separator: char, loose: bool) -> Option<(i32, u32, u32)> {
    let mut parts = value.split(separator);
    let year = parts.next()?;
    let month = parts.next()?;
    let day = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    if year.len() != 4 || !year.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let (min_len, max_len) = if loose { (1, 2) } else { (2, 2) };
    if !(min_len..=max_len).contains(&month.len())
        || !month.chars().all(|c| c.is_ascii_digit())
        || !(min_len..=max_len).contains(&day.len())
        || !day.chars().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    Some((
        year.parse::<i32>().ok()?,
        month.parse::<u32>().ok()?,
        day.parse::<u32>().ok()?,
    ))
}

fn valid_date(year: i32, month: u32, day: u32) -> bool {
    let (Ok(year), Ok(month), Ok(day)) =
        (i16::try_from(year), i8::try_from(month), i8::try_from(day))
    else {
        return false;
    };
    jiff::civil::Date::new(year, month, day).is_ok()
}

/// 解析 `@train_no 24000000G10L`；格式不合法时返回空串。
pub fn snapshot_train_no(line: &str) -> String {
    let text = line.trim();
    let Some(rest) = text.strip_prefix("@train_no") else {
        return String::new();
    };
    let mut value = rest;
    while let Some(c) = value.chars().next() {
        if c == '=' || c == ':' || c == '：' || c.is_whitespace() {
            value = &value[c.len_utf8()..];
        } else {
            break;
        }
    }
    let value = value.trim();
    if (6..=24).contains(&value.len()) && value.chars().all(|c| c.is_ascii_alphanumeric()) {
        value.to_string()
    } else {
        String::new()
    }
}

fn is_train_no_metadata(line: &str) -> bool {
    let Some(rest) = line.trim().strip_prefix("@train_no") else {
        return false;
    };
    rest.is_empty()
        || rest.starts_with('=')
        || rest.starts_with(':')
        || rest.starts_with('：')
        || rest.chars().next().is_some_and(char::is_whitespace)
}

pub(crate) fn train_number(code: &str) -> (i64, String) {
    let mut chars = code.chars();
    let Some(first) = chars.next() else {
        return (i64::MAX, code.to_string());
    };
    if !first.is_ascii_alphabetic() {
        return (i64::MAX, code.to_string());
    }
    let rest: String = chars.collect();
    let digits_len = rest.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits_len == 0 {
        return (i64::MAX, code.to_string());
    }
    let digits: String = rest.chars().take(digits_len).collect();
    let tail: String = rest.chars().skip(digits_len).collect();
    (digits.parse::<i64>().unwrap_or(i64::MAX), tail)
}

fn is_train_code(line: &str) -> bool {
    let text = line.trim();
    if text.is_empty() || text.len() > 24 {
        return false;
    }
    if text.contains('：') || text.contains('，') || text.contains('。') {
        return false;
    }
    if (1..=5).contains(&text.len()) && text.chars().all(|c| c.is_ascii_digit()) {
        return true;
    }
    let bytes = text.as_bytes();
    if !bytes[0].is_ascii_alphabetic() {
        return false;
    }
    let mut i = 1;
    while i < bytes.len() {
        if bytes[i].is_ascii_alphanumeric() {
            i += 1;
            continue;
        }
        if bytes[i] == b'/' {
            i += 1;
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_alphanumeric() {
                i += 1;
            }
            if i == start {
                return false;
            }
            continue;
        }
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> &'static str {
        "\u{feff}离线数据版本：20261127\r\n\
         开行日期：2026/11/26\r\n\
         \r\n\
         @cancelled\r\n\
         @train_no 24000000G10L\r\n\
         G1\r\n\
         北京南\t06:30\t06:30\tBJP\r\n\
         沧州西\t07:18\t07:20\r\n\
         上海虹桥\t11:24\t11:24\r\n"
    }

    #[test]
    fn parses_header_flags_and_rollover() {
        let mut data = Timetable::default();
        data.parse_text(fixture(), "", 0);
        assert_eq!(data.data_version, "20261127");
        assert_eq!(data.service_date, "2026-11-26");
        assert_eq!(data.trains.len(), 1);
        let train = &data.trains[0];
        assert_eq!(train.code, "G1");
        assert_eq!(train.type_char, 'G');
        assert!(train.cancelled);
        assert_eq!(train.train_no, "24000000G10L");
        assert_eq!(train.stops[0].dep, 390);
        assert_eq!(train.stops[1].arr, 438);
        assert_eq!(train.stops[1].dep, 440);
        assert_eq!(train.stops[2].arr, 684);
    }

    #[test]
    fn normalizes_service_dates() {
        assert_eq!(normalize_service_date("2026/11/26"), "2026-11-26");
        assert_eq!(normalize_service_date("2026-11-26"), "2026-11-26");
        assert_eq!(normalize_service_date("2026/2/3"), "2026-02-03");
        assert_eq!(normalize_service_date("2026/2/30"), "");
        assert_eq!(normalize_service_date("2026/11/26 "), "2026-11-26");
        assert_eq!(normalize_service_date("2026-1-1"), "");
        assert_eq!(normalize_service_date("2026/1/1-"), "");
        assert_eq!(normalize_service_date("2026-11/26"), "");
    }

    #[test]
    fn accepts_only_valid_train_codes() {
        assert!(is_train_code("G1"));
        assert!(is_train_code("1461"));
        assert!(is_train_code("G1/2"));
        assert!(!is_train_code("G1/"));
        assert!(!is_train_code("G1//2"));
        assert!(!is_train_code("（G1）"));
        assert!(!is_train_code("车次：G1"));
    }

    #[test]
    fn rejects_placeholder_and_out_of_range_coordinates() {
        assert!(!is_valid_coordinate(
            97.391_108_850_148_2,
            37.321_127_677_461_4
        ));
        assert!(!is_valid_coordinate(0.0, 0.0));
        assert!(!is_valid_coordinate(140.0, 40.0));
        assert!(is_valid_coordinate(116.4, 39.9));

        let mut data = Timetable::default();
        data.parse_station_list("北京西\n合肥南\n上海虹桥\n");
        data.parse_coordinates(
            "北京西\t97.3911088501482,37.3211276774614\n\
             合肥南\t0,0\n\
             上海虹桥\t121.32,31.19\n",
        );
        assert!(!data.stations[data.index["北京西"]].has_coord);
        assert!(!data.stations[data.index["合肥南"]].has_coord);
        assert!(data.stations[data.index["上海虹桥"]].has_coord);
    }

    #[test]
    fn coordinates_do_not_create_stations() {
        let mut data = Timetable::default();
        data.parse_station_list("北京西\n");
        data.parse_coordinates("上海虹桥\t121.32,31.19\n");
        data.finish_load();

        assert!(data.find_station("上海虹桥").is_none());
        assert_eq!(data.display_order, vec![data.index["北京西"]]);
    }

    #[test]
    fn exclude_stations_keeps_trains_but_hides_station() {
        let mut data = Timetable::default();
        data.parse_station_list("北京西\n上海虹桥\n");
        data.parse_text(
            "G1\n北京西\t08:00\t08:00\n上海虹桥\t12:00\t12:00\n",
            "",
            0,
        );
        data.exclude_stations("上海虹桥\n");
        data.finish_load();

        let shanghai = data.index["上海虹桥"];
        assert_eq!(data.station_name(shanghai), "上海虹桥");
        assert!(!data.display_order.contains(&shanghai));
        assert_eq!(data.trains[0].stops.len(), 2);
    }
}
