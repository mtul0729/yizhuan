//! 日期化时刻表快照：日期运算、窗口读取契约与按乘车日加载。
//!
//! 核心不打开 SQLite；正文由外壳实现 [`SnapshotSource`] 后注入。

use std::collections::HashMap;

use jiff::civil::Date;

use crate::manual_stops::{ManualStop, apply_manual_stops};
use crate::service_calendar::base_code;
use crate::snapshot_identity::{is_train_code_line, station_key_of, train_no_of};
use crate::text::{format_hm, parse_hm, split_lines};
use crate::timetable::{normalize_service_date, train_number};
use crate::train_override::TrainOverride;
use crate::types::{Stop, Timetable, Train};

/// 一行停站。分钟数从服务日 00:00 起算，允许 ≥1440 表示跨日。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotStop {
    pub station_name: String,
    pub station_code: String,
    pub arrival_min: i32,
    pub departure_min: i32,
}

/// 一趟车的结构化时刻表，对应一行 `train_schedule` 与其停站行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotSchedule {
    pub service_date: String,
    pub train_code: String,
    pub train_no: String,
    pub cancelled: bool,
    pub stops: Vec<SnapshotStop>,
}

/// 一份服务日的时刻表正文。字段与 TypeScript `SnapshotRecord` 对齐。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotRecord {
    pub service_date: String,
    pub text: String,
    pub schedules: Vec<SnapshotSchedule>,
    pub train_count: usize,
    pub data_version: String,
    pub fetched_at: String,
    pub source: String,
    pub revision: i64,
    pub content_hash: String,
}

/// 解析快照正文为结构化车次。
///
/// 跨日分钟数与 [`Timetable::parse_text`] 使用同一套顺序推算规则：首站停留
/// 与相邻站旅行时间都按 1440 取模，得到从服务日 00:00 起算的累计分钟。
/// 第 4 列电报码优先取正文，缺失时回退到 `station_codes`。
pub fn parse_snapshot_schedules(
    service_date: &str,
    text: &str,
    station_codes: &HashMap<String, String>,
) -> Vec<SnapshotSchedule> {
    let lines = split_lines(text);
    let mut schedules = Vec::new();
    let mut current: Option<SnapshotSchedule> = None;
    let mut next_cancelled = false;
    let mut next_train_no = String::new();

    for line in &lines {
        if line.is_empty() {
            continue;
        }
        let trimmed = line.trim();
        if trimmed == "@cancelled" {
            next_cancelled = true;
            continue;
        }
        if trimmed.starts_with("@train_no") {
            let train_no = train_no_of(trimmed);
            if !train_no.is_empty() {
                next_train_no = train_no;
            }
            continue;
        }
        if line.contains('\t') {
            let Some(schedule) = current.as_mut() else {
                continue;
            };
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() < 3 {
                continue;
            }
            let station_name = parts[0].trim();
            let (Some(arrival), Some(departure)) = (parse_hm(parts[1]), parse_hm(parts[2])) else {
                continue;
            };
            if station_name.is_empty() {
                continue;
            }
            let station_code = parts
                .get(3)
                .map(|value| value.trim().to_uppercase())
                .filter(|value| is_telecode(value))
                .or_else(|| station_codes.get(&station_key_of(station_name)).cloned())
                .unwrap_or_default();
            schedule.stops.push(SnapshotStop {
                station_name: station_name.to_string(),
                station_code,
                arrival_min: arrival,
                departure_min: departure,
            });
            continue;
        }
        if !is_train_code_line(trimmed) {
            continue;
        }
        if let Some(previous) = current.take() {
            push_schedule_if_complete(&mut schedules, previous);
        }
        current = Some(SnapshotSchedule {
            service_date: service_date.to_string(),
            train_code: trimmed.to_uppercase(),
            train_no: std::mem::take(&mut next_train_no),
            cancelled: std::mem::take(&mut next_cancelled),
            stops: Vec::new(),
        });
    }
    if let Some(previous) = current {
        push_schedule_if_complete(&mut schedules, previous);
    }
    schedules
}

fn is_telecode(value: &str) -> bool {
    value.chars().count() == 3
        && value
            .chars()
            .all(|ch| ch.is_ascii_uppercase() && ch.is_ascii_alphabetic())
}

fn push_schedule_if_complete(schedules: &mut Vec<SnapshotSchedule>, schedule: SnapshotSchedule) {
    if schedule.stops.len() < 2 {
        return;
    }
    let mut absolute = Vec::with_capacity(schedule.stops.len());
    let mut dep_abs = 0i32;
    for (index, stop) in schedule.stops.iter().enumerate() {
        let arr_abs = if index == 0 {
            let dwell = (stop.departure_min - stop.arrival_min).rem_euclid(1440);
            dep_abs = stop.arrival_min + dwell;
            stop.arrival_min
        } else {
            let travel =
                (stop.arrival_min - schedule.stops[index - 1].departure_min).rem_euclid(1440);
            let dwell = (stop.departure_min - stop.arrival_min).rem_euclid(1440);
            let arr_abs = dep_abs + travel;
            dep_abs = arr_abs + dwell;
            arr_abs
        };
        absolute.push(SnapshotStop {
            station_name: stop.station_name.clone(),
            station_code: stop.station_code.clone(),
            arrival_min: arr_abs,
            departure_min: dep_abs,
        });
    }
    let mut deduped: Vec<SnapshotStop> = Vec::with_capacity(absolute.len());
    for stop in absolute {
        if deduped
            .last()
            .is_some_and(|previous| previous.station_name == stop.station_name)
        {
            continue;
        }
        deduped.push(stop);
    }
    if deduped.len() < 2 {
        return;
    }
    schedules.push(SnapshotSchedule {
        stops: deduped,
        ..schedule
    });
}

/// 把结构化车次物化成可读文本缓存。时间按 `HH:mm` 输出，跨日偏移由停站
/// 顺序在重新解析时恢复；本函数只用于导出视图和回填校验。
pub fn materialize_snapshot_text(
    service_date: &str,
    data_version: &str,
    schedules: &[SnapshotSchedule],
) -> String {
    let mut lines = Vec::new();
    if !service_date.is_empty() {
        lines.push(format!("开行日期：{service_date}"));
    }
    if !data_version.is_empty() {
        lines.push(format!("离线数据版本：{data_version}"));
    }
    lines.push(format!("共计{}趟", schedules.len()));
    lines.push(String::new());
    for schedule in schedules {
        if schedule.cancelled {
            lines.push("@cancelled".to_string());
        }
        if !schedule.train_no.is_empty() {
            lines.push(format!("@train_no {}", schedule.train_no));
        }
        lines.push(schedule.train_code.clone());
        for stop in &schedule.stops {
            lines.push(format!(
                "{}\t{}\t{}\t{}",
                stop.station_name,
                format_hm(stop.arrival_min),
                format_hm(stop.departure_min),
                stop.station_code
            ));
        }
        lines.push(String::new());
    }
    lines.join("\n")
}

/// 把单趟覆盖块展开进结构化车次。同基本车次替换，缺失车次追加。
pub fn apply_overrides_to_schedules(
    schedules: &mut Vec<SnapshotSchedule>,
    service_date: &str,
    overrides: &[TrainOverride],
    station_codes: &HashMap<String, String>,
) {
    for entry in overrides {
        let code = base_code(&entry.train_code);
        if code.is_empty() {
            continue;
        }
        let mut blocks = parse_snapshot_schedules(service_date, &entry.text, station_codes);
        let Some(block) = blocks.drain(..).next() else {
            continue;
        };
        if let Some(position) = schedules
            .iter()
            .position(|schedule| base_code(&schedule.train_code) == code)
        {
            schedules[position] = block;
        } else {
            schedules.push(block);
        }
    }
}

/// 不含正文的快照元数据；同步编排只关心车次数、版本与修订号。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotMeta {
    pub service_date: String,
    pub train_count: usize,
    pub data_version: String,
    pub fetched_at: String,
    pub source: String,
    pub revision: i64,
    pub content_hash: String,
}

/// 查询窗口的只读数据源；空窗口返回空数组，不抛错。
pub trait SnapshotSource {
    fn read_window(&self, from: &str, to: &str) -> Result<Vec<SnapshotRecord>, String>;
    fn nearest(&self, reference_date: &str) -> Result<Option<SnapshotRecord>, String>;
}

/// 严格 ISO 日期：`YYYY-MM-DD`，且必须是真实存在的日历日。
pub fn is_iso_date(text: &str) -> bool {
    parse_iso_date(text).is_some()
}

fn parse_iso_date(text: &str) -> Option<Date> {
    let bytes = text.as_bytes();
    if bytes.len() != 10
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !bytes[..4].iter().all(u8::is_ascii_digit)
        || !bytes[5..7].iter().all(u8::is_ascii_digit)
        || !bytes[8..].iter().all(u8::is_ascii_digit)
    {
        return None;
    }
    text.parse::<Date>().ok()
}

/// 在 ISO 日期上加减自然日；输入不合法时返回空串。
pub fn add_days_iso(service_date: &str, days: i32) -> String {
    let Some(date) = parse_iso_date(service_date) else {
        return String::new();
    };
    date.checked_add(jiff::Span::new().days(days))
        .map(|date| date.to_string())
        .unwrap_or_default()
}

/// `to - from` 的日历日差；任一日期不合法时按 TypeScript 契约返回 0。
pub fn days_between_iso(from: &str, to: &str) -> i32 {
    let (Some(from), Some(to)) = (parse_iso_date(from), parse_iso_date(to)) else {
        return 0;
    };
    from.until(to).map(|span| span.get_days()).unwrap_or(0)
}

/// 从时刻表头读取车次数；快照仓库用它拒绝空快照。
pub fn count_timetable_trains(text: &str) -> usize {
    let head: String = text.chars().take(4096).collect();
    let mut rest = head.as_str();
    while let Some(position) = rest.find("共计") {
        let after = &rest[position + "共计".len()..];
        let digits_len = after
            .chars()
            .take_while(|ch| ch.is_ascii_digit())
            .map(char::len_utf8)
            .sum::<usize>();
        if digits_len > 0 && after[digits_len..].starts_with('趟') {
            return after[..digits_len].parse().unwrap_or(0);
        }
        rest = after;
    }
    0
}

/// 绝对日差最小的快照；同日差时取较早日期，宁可保守地标旧。
pub fn nearest_snapshot_date(dates: &[String], travel_date: &str) -> String {
    let mut best = String::new();
    let mut best_diff = i32::MAX;
    for date in dates {
        let diff = days_between_iso(travel_date, date).abs();
        if diff < best_diff || (diff == best_diff && (best.is_empty() || date < &best)) {
            best = date.clone();
            best_diff = diff;
        }
    }
    best
}

/// 从数据源读取 `[乘车日 - 2, 乘车日 + maxArrivalDays]` 并加载窗口。
///
/// 窗口内没有正文时返回 `Ok(None)`，调用方应回退到单份种子时刻表。
pub fn load_window_from_source(
    reference: &Timetable,
    source: &dyn SnapshotSource,
    travel_date: &str,
    max_arrival_days: i32,
    seed: Option<&Timetable>,
) -> Result<Option<Timetable>, String> {
    load_window_from_source_with_manual_stops(
        reference,
        source,
        travel_date,
        max_arrival_days,
        seed,
        &[],
    )
}

/// 与 [`load_window_from_source`] 相同，但在归组前应用手动补站。
pub fn load_window_from_source_with_manual_stops(
    reference: &Timetable,
    source: &dyn SnapshotSource,
    travel_date: &str,
    max_arrival_days: i32,
    seed: Option<&Timetable>,
    manual_stops: &[ManualStop],
) -> Result<Option<Timetable>, String> {
    let travel_date = normalize_service_date(travel_date);
    if travel_date.is_empty() {
        return Ok(None);
    }
    let from = add_days_iso(&travel_date, -2);
    let to = add_days_iso(&travel_date, max_arrival_days.max(0));
    let records = source.read_window(&from, &to)?;
    Ok(load_window_with_manual_stops(
        reference,
        seed,
        &records,
        &travel_date,
        max_arrival_days,
        manual_stops,
    ))
}

/// 按乘车日期平铺多份快照，语义对齐 TypeScript `TimetableLoader.loadWindow`。
///
/// `reference` 提供站名列表与坐标；`seed` 提供此前由正文补出来的站，避免换日期
/// 后站 ID 漂移。同城接驳边必须在正文解析完成后由外壳统一重建。
pub fn load_window(
    reference: &Timetable,
    seed: Option<&Timetable>,
    records: &[SnapshotRecord],
    travel_date: &str,
    max_arrival_days: i32,
) -> Option<Timetable> {
    load_window_with_manual_stops(reference, seed, records, travel_date, max_arrival_days, &[])
}

/// 按乘车日期平铺多份快照，并在 `finish_load` 前合并手动补站。
pub fn load_window_with_manual_stops(
    reference: &Timetable,
    seed: Option<&Timetable>,
    records: &[SnapshotRecord],
    travel_date: &str,
    max_arrival_days: i32,
    manual_stops: &[ManualStop],
) -> Option<Timetable> {
    let travel_date = normalize_service_date(travel_date);
    if travel_date.is_empty() {
        return None;
    }
    let from = add_days_iso(&travel_date, -2);
    let to = add_days_iso(&travel_date, max_arrival_days.max(0));
    let mut selected: Vec<&SnapshotRecord> = records
        .iter()
        .filter(|record| {
            record.service_date >= from
                && record.service_date <= to
                && !record.text.trim().is_empty()
        })
        .collect();
    if selected.is_empty() {
        return None;
    }
    selected.sort_by(|a, b| a.service_date.cmp(&b.service_date));

    let mut data = Timetable {
        stations: reference.stations.clone(),
        index: reference.index.clone(),
        platforms: reference.platforms.clone(),
        display_order: reference.display_order.clone(),
        excluded: reference.excluded.clone(),
        windowed: true,
        window_start_date: travel_date.clone(),
        ..Timetable::default()
    };
    if let Some(seed) = seed {
        for station in &seed.stations {
            data.add_station_from(station);
        }
    }

    let mut used = Vec::with_capacity(selected.len());
    for record in selected {
        let offset = days_between_iso(&travel_date, &record.service_date) * 1440;
        if record.schedules.is_empty() {
            data.parse_text(&record.text, &record.service_date, offset);
        } else {
            if data.data_version.is_empty() {
                data.data_version = record.data_version.clone();
            }
            for schedule in &record.schedules {
                push_schedule(&mut data, schedule, offset);
            }
        }
        used.push(record.service_date.clone());
    }
    if data.trains.is_empty() {
        return None;
    }

    data.snapshot_dates = used;
    data.service_date = travel_date.clone();
    data.as_of_date = nearest_snapshot_date(&data.snapshot_dates, &travel_date);
    if !data.snapshot_dates.iter().any(|date| date == &travel_date) {
        data.warnings.push(format!(
            "没有 {travel_date} 当天的时刻表快照，窗口内车次可能不完整。"
        ));
    }
    apply_manual_stops(&mut data, manual_stops);
    data.finish_load();
    Some(data)
}

fn push_schedule(data: &mut Timetable, schedule: &SnapshotSchedule, offset_minutes: i32) {
    let mut stops: Vec<Stop> = Vec::with_capacity(schedule.stops.len());
    for raw in &schedule.stops {
        let station = data.new_station(&raw.station_name);
        if stops.last().map(|stop| stop.station) == Some(station) {
            continue;
        }
        stops.push(Stop {
            station,
            arr: raw.arrival_min + offset_minutes,
            dep: raw.departure_min + offset_minutes,
        });
    }
    if stops.len() < 2 {
        return;
    }
    for stop in &stops {
        data.served.insert(stop.station);
    }
    let code = schedule.train_code.to_uppercase();
    let type_char = code
        .chars()
        .next()
        .filter(|value| value.is_ascii_alphabetic())
        .map(|value| value.to_ascii_uppercase())
        .unwrap_or('N');
    let (number_value, tail) = train_number(&code);
    let schedule_key = if schedule.service_date.is_empty() {
        String::new()
    } else {
        format!("{}:{code}", schedule.service_date)
    };
    data.trains.push(Train {
        code,
        type_char,
        stops,
        number_value,
        tail,
        service_date: schedule.service_date.clone(),
        schedule_key,
        train_no: schedule.train_no.clone(),
        cancelled: schedule.cancelled,
        group_id: 0,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(service_date: &str, text: &str) -> SnapshotRecord {
        SnapshotRecord {
            service_date: service_date.to_string(),
            text: text.to_string(),
            schedules: Vec::new(),
            train_count: 0,
            data_version: String::new(),
            fetched_at: String::new(),
            source: "test".to_string(),
            revision: 0,
            content_hash: String::new(),
        }
    }

    fn snapshot(service_date: &str, trains: &[(&str, &str, &str, &str, &str)]) -> SnapshotRecord {
        let mut text = format!("开行日期：{service_date}\n离线数据版本：test\n");
        for (code, from, depart, to, arrive) in trains {
            text.push_str(&format!(
                "{code}\n{from}\t{depart}\t{depart}\n{to}\t{arrive}\t{arrive}\n"
            ));
        }
        record(service_date, &text)
    }

    fn reference() -> Timetable {
        let mut data = Timetable::default();
        data.parse_station_list("甲站\n乙站\n丙站\n");
        data
    }

    #[test]
    fn validates_and_shifts_iso_dates() {
        assert!(is_iso_date("2026-11-26"));
        assert!(is_iso_date("2024-02-29"));
        assert!(!is_iso_date("2026-2-3"));
        assert!(!is_iso_date("2026-02-30"));
        assert!(!is_iso_date("2026/11/26"));
        assert_eq!(add_days_iso("2026-11-30", 1), "2026-12-01");
        assert_eq!(add_days_iso("2026-01-01", -2), "2025-12-30");
        assert_eq!(add_days_iso("2024-02-28", 1), "2024-02-29");
        assert_eq!(add_days_iso("bad", 1), "");
        assert_eq!(days_between_iso("2026-11-26", "2026-11-28"), 2);
        assert_eq!(days_between_iso("2026-11-28", "2026-11-26"), -2);
        assert_eq!(days_between_iso("bad", "2026-11-26"), 0);
    }

    #[test]
    fn counts_timetable_header_trains() {
        assert_eq!(count_timetable_trains("共计42趟\nG1\n"), 42);
        assert_eq!(count_timetable_trains("说明\n共计 42 趟\n"), 0);
        assert_eq!(count_timetable_trains("共计趟\n"), 0);
        assert_eq!(count_timetable_trains("没有统计"), 0);
    }

    #[test]
    fn picks_nearest_snapshot_and_prefers_earlier_on_tie() {
        let tie = vec!["2026-11-27".to_string(), "2026-11-25".to_string()];
        assert_eq!(nearest_snapshot_date(&tie, "2026-11-26"), "2026-11-25");

        let dates = vec![
            "2026-11-24".to_string(),
            "2026-11-28".to_string(),
            "2026-11-25".to_string(),
        ];
        assert_eq!(nearest_snapshot_date(&dates, "2026-11-26"), "2026-11-25");
        assert_eq!(nearest_snapshot_date(&[], "2026-11-26"), "");
    }

    #[test]
    fn loads_window_with_offsets_and_metadata() {
        let records = vec![
            snapshot("2026-11-24", &[("G0", "甲站", "12:00", "乙站", "13:00")]),
            snapshot("2026-11-26", &[("G1", "甲站", "05:00", "乙站", "06:00")]),
            snapshot("2026-11-27", &[("G2", "乙站", "00:30", "丙站", "01:30")]),
            snapshot("2026-11-30", &[("G9", "甲站", "08:00", "乙站", "09:00")]),
        ];
        let data = load_window(&reference(), None, &records, "2026-11-26", 1).unwrap();

        assert!(data.windowed);
        assert_eq!(data.window_start_date, "2026-11-26");
        assert_eq!(data.service_date, "2026-11-26");
        assert_eq!(data.as_of_date, "2026-11-26");
        assert_eq!(
            data.snapshot_dates,
            vec!["2026-11-24", "2026-11-26", "2026-11-27"],
            "窗口 [D-2, D+1] 之外或正文为空的快照不应进入"
        );
        assert_eq!(data.trains.len(), 3);

        let g0 = data.trains.iter().find(|train| train.code == "G0").unwrap();
        assert_eq!(g0.stops[0].dep, -2880 + 12 * 60, "D-2 平移到查询日时间轴");

        let g1 = data.trains.iter().find(|train| train.code == "G1").unwrap();
        assert_eq!(g1.service_date, "2026-11-26");
        assert_eq!(g1.schedule_key, "2026-11-26:G1");
        assert_eq!(g1.stops[0].dep, 300);

        let g2 = data.trains.iter().find(|train| train.code == "G2").unwrap();
        assert_eq!(g2.service_date, "2026-11-27");
        assert_eq!(g2.schedule_key, "2026-11-27:G2");
        assert_eq!(g2.stops[0].dep, 1440 + 30, "次日服务日平移到查询日时间轴");
        assert_eq!(g2.stops[1].arr, 1440 + 90);
    }

    #[test]
    fn filters_empty_text_and_out_of_window_records() {
        let records = vec![
            record("2026-11-25", "  \n"),
            snapshot("2026-11-26", &[("G1", "甲站", "05:00", "乙站", "06:00")]),
        ];
        let data = load_window(&reference(), None, &records, "2026-11-26", 0).unwrap();
        assert_eq!(data.snapshot_dates, vec!["2026-11-26"]);
        assert_eq!(data.trains.len(), 1);

        assert!(load_window(&reference(), None, &[], "2026-11-26", 0).is_none());
        assert!(load_window(&reference(), None, &records, "bad", 0).is_none());
    }

    #[test]
    fn warns_when_travel_day_is_missing() {
        let records = vec![snapshot(
            "2026-11-25",
            &[("G1", "甲站", "05:00", "乙站", "06:00")],
        )];
        let data = load_window(&reference(), None, &records, "2026-11-26", 0).unwrap();
        assert_eq!(data.snapshot_dates, vec!["2026-11-25"]);
        assert_eq!(data.as_of_date, "2026-11-25");
        assert_eq!(data.service_date, "2026-11-26");
        assert!(
            data.warnings
                .iter()
                .any(|warning| warning.contains("没有 2026-11-26 当天"))
        );
    }

    #[test]
    fn keeps_seed_stations_outside_reference_lists() {
        let mut seed = Timetable::default();
        let missing = seed.new_station("丁站");
        seed.stations[missing].has_coord = true;
        seed.stations[missing].lon = 120.0;
        seed.stations[missing].lat = 30.0;

        let records = vec![snapshot(
            "2026-11-26",
            &[("G1", "甲站", "05:00", "丁站", "06:00")],
        )];
        let data = load_window(&reference(), Some(&seed), &records, "2026-11-26", 0).unwrap();
        let id = data.find_station("丁站").unwrap();
        assert_eq!(data.stations[id].lon, 120.0);
        assert!(data.stations[id].has_coord);
    }

    #[test]
    fn window_mode_blocks_next_day_first_leg() {
        use crate::search::{SearchOptions, direct_search};

        let records = vec![
            snapshot("2026-11-26", &[("D1", "甲站", "23:00", "乙站", "23:59")]),
            snapshot("2026-11-27", &[("D2", "甲站", "00:30", "乙站", "01:30")]),
        ];
        let data = load_window(&reference(), None, &records, "2026-11-26", 1).unwrap();
        let from = data.find_station("甲站").unwrap();
        let to = data.find_station("乙站").unwrap();
        let journeys = direct_search(&data, from, to, &SearchOptions::default());
        assert_eq!(journeys.len(), 1, "次日零点的车只能作为换乘，不能当首段");
        assert_eq!(journeys[0].legs[0].code, "D1");
    }

    #[test]
    fn parses_cross_day_schedules_and_station_codes() {
        let text = "@cancelled\n@train_no G123456789\nG1\n\
                    甲站\t23:50\t23:59\tABC\n\
                    乙站\t00:30\t00:40\tDEF\n";
        let schedules = parse_snapshot_schedules("2026-12-05", text, &HashMap::new());
        assert_eq!(schedules.len(), 1);
        let schedule = &schedules[0];
        assert_eq!(schedule.train_code, "G1");
        assert_eq!(schedule.train_no, "G123456789");
        assert!(schedule.cancelled);
        assert_eq!(schedule.stops[0].arrival_min, 23 * 60 + 50);
        assert_eq!(schedule.stops[0].departure_min, 23 * 60 + 59);
        assert_eq!(schedule.stops[1].arrival_min, 1440 + 30);
        assert_eq!(schedule.stops[1].departure_min, 1440 + 40);
        assert_eq!(schedule.stops[0].station_code, "ABC");
        assert_eq!(schedule.stops[1].station_code, "DEF");
    }

    #[test]
    fn materialized_text_round_trips_through_parser() {
        let text = "G1\n甲站\t23:50\t23:59\tABC\n乙站\t00:30\t00:40\tDEF\n";
        let schedules = parse_snapshot_schedules("2026-12-05", text, &HashMap::new());
        let materialized = materialize_snapshot_text("2026-12-05", "test", &schedules);
        let reparsed = parse_snapshot_schedules("2026-12-05", &materialized, &HashMap::new());
        assert_eq!(reparsed, schedules);
    }

    #[test]
    fn loads_structured_records_without_parsing_text() {
        let schedules = parse_snapshot_schedules(
            "2026-12-05",
            "G1\n甲站\t05:00\t05:10\n乙站\t06:00\t06:10\n",
            &HashMap::new(),
        );
        let records = vec![SnapshotRecord {
            service_date: "2026-12-05".to_string(),
            text: "这段正文不应被解析".to_string(),
            schedules,
            train_count: 1,
            data_version: "test".to_string(),
            fetched_at: String::new(),
            source: "test".to_string(),
            revision: 1,
            content_hash: String::new(),
        }];
        let data = load_window(&reference(), None, &records, "2026-12-05", 0).unwrap();
        assert_eq!(data.trains.len(), 1);
        assert_eq!(data.trains[0].service_date, "2026-12-05");
        assert_eq!(data.trains[0].stops[0].dep, 310);
        assert_eq!(data.trains[0].stops[1].arr, 360);
    }

    #[test]
    fn applies_overrides_as_structured_rows() {
        let mut schedules = parse_snapshot_schedules(
            "2026-12-05",
            "G1\n甲站\t05:00\t05:10\n乙站\t06:00\t06:10\n",
            &HashMap::new(),
        );
        let overrides = vec![TrainOverride::new(
            "G1",
            "G1\n甲站\t05:00\t05:10\n丙站\t05:40\t05:45\n乙站\t06:30\t06:40\n",
        )];
        apply_overrides_to_schedules(&mut schedules, "2026-12-05", &overrides, &HashMap::new());
        assert_eq!(schedules.len(), 1);
        assert_eq!(schedules[0].stops.len(), 3);
        assert_eq!(schedules[0].stops[1].station_name, "丙站");
        assert_eq!(schedules[0].stops[2].arrival_min, 6 * 60 + 30);
    }
}
