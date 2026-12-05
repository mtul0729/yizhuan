//! 手动补站：独立文件保存、一键更新不覆盖、载入时刻表后立即合并。
//!
//! 移植自 TypeScript `packages/core/src/manualStops.ts`。核心只处理文本与
//! 时刻表结构，文件读写留在宿主层；补站必须在 `Timetable::finish_load`
//! 之前应用，才能参与双编号归组和搜索索引。

use std::collections::{HashMap, HashSet};

use serde::Serialize;

use crate::text::{format_hm, split_lines};
use crate::types::{Stop, Timetable, Train};

pub const MANUAL_STOPS_FILE: &str = "手动停靠站.txt";

/// 一行手动补站。`day = -1` 表示由前后站推断跨天。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManualStop {
    pub code: String,
    pub station: String,
    pub arr: i32,
    pub dep: i32,
    pub day: i32,
    pub source_line: usize,
    pub source: String,
    pub checked_at: String,
}

/// 应用手动补站后的统计。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManualApplyResult {
    pub applied: usize,
    pub created: usize,
    pub skipped: usize,
    pub warnings: Vec<String>,
}

/// 解析 `"HH:MM"` / `次日HH:MM` / `第2天HH:MM` / `+1 HH:MM`。
/// 返回 `(ok, clock, day)`；`day = -1` 表示未指定。
pub fn parse_manual_clock(text: &str) -> (bool, i32, i32) {
    let mut day = -1;
    let mut value = text.trim();
    if value.is_empty() {
        return (false, -1, day);
    }
    if let Some(rest) = value.strip_prefix("次日") {
        day = 1;
        value = rest.trim();
    } else if let Some(rest) = value.strip_prefix('第') {
        if let Some(close) = rest.find('天')
            && close > 0
            && let Some(parsed) = parse_strict_int(&rest[..close])
            && (0..=9).contains(&parsed)
        {
            day = parsed;
            value = rest[close + '天'.len_utf8()..].trim();
        }
    } else if let Some(rest) = value.strip_prefix('+')
        && let Some(space) = rest.find(' ')
        && space > 0
        && let Some(parsed) = parse_strict_int(&rest[..space])
        && (0..=9).contains(&parsed)
    {
        day = parsed;
        value = rest[space + 1..].trim();
    }
    let Some(colon) = value.find(':') else {
        return (false, -1, day);
    };
    if colon == 0 {
        return (false, -1, day);
    }
    let Some(hour) = parse_strict_int(&value[..colon]) else {
        return (false, -1, day);
    };
    let Some(minute) = parse_strict_int(&value[colon + 1..]) else {
        return (false, -1, day);
    };
    if !(0..=23).contains(&hour) || !(0..=59).contains(&minute) {
        return (false, -1, day);
    }
    (true, hour * 60 + minute, day)
}

fn parse_strict_int(value: &str) -> Option<i32> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    let digits = value.strip_prefix('-').unwrap_or(value);
    if digits.is_empty() || !digits.chars().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

fn is_comment(line: &str) -> bool {
    line.starts_with('#') || line.starts_with("//") || line.starts_with(';')
}

/// 解析 `手动停靠站.txt` 正文；坏行静默跳过，行为与 TypeScript 一致。
pub fn load_manual_stops(text: &str, checked_at: &str) -> Vec<ManualStop> {
    let mut stops = Vec::new();
    for (index, raw) in split_lines(text).iter().enumerate() {
        let line = raw.trim();
        if line.is_empty() || is_comment(line) {
            continue;
        }
        let mut parts: Vec<&str> = line.split('\t').collect();
        if parts.len() < 4 {
            parts = split_manual_columns(line);
        }
        if parts.len() < 4 {
            continue;
        }
        let (arr_ok, arr, mut day) = parse_manual_clock(parts[2]);
        let (dep_ok, dep, dep_day) = parse_manual_clock(parts[3]);
        if !arr_ok || !dep_ok {
            continue;
        }
        if day < 0 {
            day = dep_day;
        }
        if let Some(raw_day) = parts.get(4) {
            let raw_day = raw_day.trim();
            if raw_day == "自动" {
                day = -1;
            } else if let Some(parsed) = parse_strict_int(raw_day)
                && (0..=9).contains(&parsed)
            {
                day = parsed;
            }
        }
        let code = parts[0].trim().to_uppercase();
        let station = parts[1].trim().to_string();
        if code.is_empty() || station.is_empty() {
            continue;
        }
        stops.push(ManualStop {
            code,
            station,
            arr,
            dep,
            day,
            source_line: index + 1,
            source: MANUAL_STOPS_FILE.to_string(),
            checked_at: checked_at.to_string(),
        });
    }
    stops
}

fn split_manual_columns(line: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut separator = false;
    for (index, ch) in line.char_indices() {
        if ch == '\u{3000}' || ch == ' ' || ch == ',' {
            if !separator && index > start {
                parts.push(&line[start..index]);
            }
            separator = true;
            start = index + ch.len_utf8();
        } else if separator {
            separator = false;
            start = index;
        }
    }
    if start < line.len() {
        parts.push(&line[start..]);
    }
    parts
}

/// 生成保存正文：保留用户注释，跳过软件自动生成的说明行。
pub fn save_manual_stops_text(existing: &str, stops: &[ManualStop]) -> String {
    let mut comments = Vec::new();
    for raw in split_lines(existing) {
        let line = raw.trim();
        if !is_comment(line) {
            continue;
        }
        if line.contains("格式：") || line.contains("跨天由程序") {
            continue;
        }
        comments.push(line.to_string());
    }

    let mut lines = vec![
        "# 手工补录的停靠站：12306/离线库未显示、但实际停靠的站。".to_string(),
        "# 格式：车次<Tab>站名<Tab>到达<Tab>出发<Tab>天数（每行一个站）".to_string(),
        "# 天数列：自动=按前后站推断，0=当日，1=次日，2=第2天……".to_string(),
        "# 时间也可以直接写 次日00:30 / 第2天00:30 / +1 00:30（优先于天数列）。".to_string(),
        "# 也可以在软件的 “一键更新” 页点 “手动补站” 窗口添加。".to_string(),
    ];
    lines.extend(comments);
    lines.push(String::new());
    for stop in stops {
        lines.push(format!(
            "{}\t{}\t{}\t{}\t{}",
            stop.code,
            stop.station,
            format_hm(stop.arr),
            format_hm(stop.dep),
            if stop.day < 0 {
                "自动".to_string()
            } else {
                stop.day.to_string()
            }
        ));
    }
    let mut text = String::new();
    for line in lines {
        text.push_str(&line);
        text.push_str("\r\n");
    }
    text
}

/// 支持 `G1234/G1235` 双编号：输入任意编号都能找到。
pub fn find_manual_trains<'a>(data: &'a Timetable, code: &str) -> Vec<&'a Train> {
    let key = code.trim().to_uppercase();
    if key.is_empty() {
        return Vec::new();
    }
    data.trains
        .iter()
        .filter(|train| {
            train
                .code
                .split('/')
                .any(|part| part.trim().to_uppercase() == key)
        })
        .collect()
}

/// 在 `finish_load` 之前应用手动补站。
pub fn apply_manual_stops(data: &mut Timetable, stops: &[ManualStop]) -> ManualApplyResult {
    let mut result = ManualApplyResult::default();
    if stops.is_empty() {
        return result;
    }

    let mut groups: HashMap<String, Vec<&ManualStop>> = HashMap::new();
    let mut order = Vec::new();
    for stop in stops {
        let key = stop.code.trim().to_uppercase();
        if key.is_empty() || stop.station.is_empty() {
            result.skipped += 1;
            continue;
        }
        if !groups.contains_key(&key) {
            order.push(key.clone());
        }
        groups.entry(key).or_default().push(stop);
    }

    for key in order {
        let group = &groups[&key];
        let has_train = data.trains.iter().any(|train| {
            train
                .code
                .split('/')
                .any(|part| part.trim().to_uppercase() == key)
        });
        if has_train {
            let mut seen = HashSet::new();
            let mut target_ids = Vec::new();
            for train in &data.trains {
                if !train
                    .code
                    .split('/')
                    .any(|part| part.trim().to_uppercase() == key)
                {
                    continue;
                }
                let schedule = schedule_key(train);
                if !schedule.is_empty() {
                    for (other_id, other) in data.trains.iter().enumerate() {
                        if schedule_key(other) == schedule && seen.insert(other_id) {
                            target_ids.push(other_id);
                        }
                    }
                }
            }
            for target in target_ids {
                for stop in group {
                    if insert_manual_stop(data, target, stop) {
                        result.applied += 1;
                    } else {
                        result.skipped += 1;
                    }
                }
            }
            continue;
        }

        if group.len() >= 2 {
            match build_manual_train(data, &key, group) {
                Some(train) => {
                    data.trains.push(train);
                    result.created += 1;
                }
                None => {
                    result.skipped += 1;
                    result
                        .warnings
                        .push(format!("车次 {key} 的手工站时间无法排序，已跳过"));
                }
            }
        } else {
            result.skipped += 1;
            result
                .warnings
                .push(format!("车次 {key} 不在时刻表中，手工站不足 2 个，已跳过"));
        }
    }
    result
}

fn schedule_key(train: &Train) -> String {
    if train.stops.is_empty() {
        return String::new();
    }
    let mut key = String::new();
    for stop in &train.stops {
        key.push_str(&format!("{}:{}:{};", stop.station, stop.arr, stop.dep));
    }
    key
}

fn insert_manual_stop(data: &mut Timetable, train_id: usize, stop: &ManualStop) -> bool {
    if !(0..=1439).contains(&stop.arr) {
        return false;
    }
    let station_id = data.new_station(&stop.station);
    if data.trains[train_id]
        .stops
        .iter()
        .any(|existing| existing.station == station_id)
    {
        return false;
    }
    data.served.insert(station_id);

    let stops = &data.trains[train_id].stops;
    let n = stops.len();
    let mut dwell = stop.dep - stop.arr;
    if dwell <= 0 {
        dwell += 1440;
    }
    if dwell <= 0 || dwell > 240 {
        dwell = 1;
    }

    let (best_abs, best_idx) = if stop.day >= 0 {
        let best_abs = stop.arr + stop.day * 1440;
        let best_idx = stops
            .iter()
            .position(|existing| existing.arr > best_abs)
            .unwrap_or(n);
        (best_abs, best_idx)
    } else {
        let mut best_abs = stop.arr;
        let mut best_idx = n;
        let mut best_score = i32::MAX;
        for day in 0..=3 {
            let abs = stop.arr + day * 1440;
            let idx = stops
                .iter()
                .position(|existing| existing.arr > abs)
                .unwrap_or(n);
            let lo = if idx > 0 { stops[idx - 1].dep } else { 0 };
            let has_hi = idx < n;
            let hi = if has_hi { stops[idx].arr } else { 0 };
            let score = if abs < lo {
                lo - abs
            } else if has_hi && abs > hi {
                abs - hi
            } else {
                0
            };
            if score < best_score {
                best_score = score;
                best_abs = abs;
                best_idx = idx;
            }
            if score == 0 {
                break;
            }
        }
        (best_abs, best_idx)
    };

    let train = &mut data.trains[train_id];
    train.stops.insert(
        best_idx,
        Stop {
            station: station_id,
            arr: best_abs,
            dep: best_abs + dwell,
        },
    );
    true
}

fn build_manual_train(data: &mut Timetable, code: &str, stops: &[&ManualStop]) -> Option<Train> {
    let mut result_stops = Vec::new();
    let mut day = 0;
    let mut last_dep = -1;
    for stop in stops {
        if !(0..=1439).contains(&stop.arr) {
            continue;
        }
        let abs = if stop.day >= 0 {
            let mut abs = stop.arr + stop.day * 1440;
            let mut bump = 0;
            while abs < last_dep && bump < 5 {
                bump += 1;
                abs += 1440;
            }
            abs
        } else {
            let mut abs = stop.arr + day * 1440;
            while abs < last_dep && day < 5 {
                day += 1;
                abs = stop.arr + day * 1440;
            }
            abs
        };
        let mut dwell = stop.dep - stop.arr;
        if dwell <= 0 {
            dwell += 1440;
        }
        if dwell <= 0 || dwell > 240 {
            dwell = 1;
        }
        let station_id = data.new_station(&stop.station);
        if result_stops
            .last()
            .is_some_and(|existing: &Stop| existing.station == station_id)
        {
            continue;
        }
        let dep = abs + dwell;
        result_stops.push(Stop {
            station: station_id,
            arr: abs,
            dep,
        });
        last_dep = dep;
    }
    if result_stops.len() < 2 {
        for stop in &result_stops {
            data.served.insert(stop.station);
        }
        return None;
    }

    for stop in &result_stops {
        data.served.insert(stop.station);
    }
    let type_char = code
        .chars()
        .next()
        .filter(|ch| ch.is_ascii_alphabetic())
        .map(|ch| ch.to_ascii_uppercase())
        .unwrap_or('N');
    Some(Train {
        code: code.to_string(),
        type_char,
        stops: result_stops,
        number_value: i64::MAX,
        tail: code.to_string(),
        service_date: String::new(),
        schedule_key: String::new(),
        train_no: String::new(),
        cancelled: false,
        group_id: 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_data() -> Timetable {
        let mut data = Timetable::default();
        data.parse_station_list("甲站\n乙站\n丙站\n");
        data.parse_text(
            "G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:05\n",
            "2026-12-01",
            0,
        );
        data.finish_load();
        data
    }

    #[test]
    fn parses_clock_variants() {
        assert_eq!(parse_manual_clock("08:05"), (true, 485, -1));
        assert_eq!(parse_manual_clock("次日00:30"), (true, 30, 1));
        assert_eq!(parse_manual_clock("第2天01:02"), (true, 62, 2));
        assert_eq!(parse_manual_clock("+1 00:30"), (true, 30, 1));
        assert_eq!(parse_manual_clock("24:00"), (false, -1, -1));
        assert_eq!(parse_manual_clock("自动"), (false, -1, -1));
    }

    #[test]
    fn loads_and_saves_without_auto_comments() {
        let text = "# 自定义备注\n# 格式：软件生成\nG1\t丙站\t11:00\t11:05\t自动\n坏行\n";
        let stops = load_manual_stops(text, "now");
        assert_eq!(stops.len(), 1);
        assert_eq!(stops[0].day, -1);
        let saved = save_manual_stops_text(text, &stops);
        assert!(saved.contains("# 自定义备注"));
        assert!(!saved.contains("# 格式：软件生成"));
        assert!(saved.contains("G1\t丙站\t11:00\t11:05\t自动"));
    }

    #[test]
    fn inserts_stop_between_neighbors() {
        let mut data = sample_data();
        let stops = load_manual_stops("G1\t丙站\t09:00\t09:05\t自动\n", "now");
        let result = apply_manual_stops(&mut data, &stops);
        assert_eq!(result.applied, 1);
        let train = &data.trains[0];
        assert_eq!(train.stops.len(), 3);
        assert_eq!(
            data.station_name(train.stops[1].station),
            "丙站",
            "补站应落在甲乙之间"
        );
        assert_eq!(train.stops[1].arr, 540);
        assert_eq!(train.stops[1].dep, 545);
    }

    #[test]
    fn creates_manual_train_when_missing() {
        let mut data = sample_data();
        let stops = load_manual_stops(
            "G9\t甲站\t06:00\t06:00\t0\nG9\t乙站\t07:00\t07:00\t0\n",
            "now",
        );
        let result = apply_manual_stops(&mut data, &stops);
        assert_eq!(result.created, 1);
        assert_eq!(data.trains.len(), 2);
        assert_eq!(data.trains[1].code, "G9");
        assert_eq!(data.trains[1].stops.len(), 2);
    }

    #[test]
    fn applies_to_all_same_schedule_numbers() {
        let mut data = Timetable::default();
        data.parse_station_list("甲站\n乙站\n丙站\n");
        data.parse_text(
            "G1/G2\n甲站\t08:00\t08:00\n乙站\t10:00\t10:05\n",
            "2026-12-01",
            0,
        );
        data.finish_load();
        let stops = load_manual_stops("G2\t丙站\t09:00\t09:05\t自动\n", "now");
        let result = apply_manual_stops(&mut data, &stops);
        assert_eq!(result.applied, 1);
        assert_eq!(data.trains.len(), 1, "同一排班不应复制车次");
        assert_eq!(data.trains[0].stops.len(), 3);
    }
}
