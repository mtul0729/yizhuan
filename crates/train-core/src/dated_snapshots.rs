//! 日期化时刻表快照：日期运算、窗口读取契约与按乘车日加载。
//!
//! 核心不打开 SQLite；正文由外壳实现 [`SnapshotSource`] 后注入。

use jiff::civil::Date;

use crate::manual_stops::{ManualStop, apply_manual_stops};
use crate::timetable::normalize_service_date;
use crate::types::Timetable;

/// 一份服务日的时刻表正文。字段与 TypeScript `SnapshotRecord` 对齐。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotRecord {
    pub service_date: String,
    pub text: String,
    pub train_count: usize,
    pub data_version: String,
    pub fetched_at: String,
    pub source: String,
    pub revision: i64,
    pub content_hash: String,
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
        data.parse_text(&record.text, &record.service_date, offset);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn record(service_date: &str, text: &str) -> SnapshotRecord {
        SnapshotRecord {
            service_date: service_date.to_string(),
            text: text.to_string(),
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
}
