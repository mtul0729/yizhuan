//! 按站按日发车索引：从整日快照正文派生，不替代快照本身。
//!
//! 索引只回答“某站某天有哪些车、几点发”，跨日期与按站查询复用同一套
//! 站名归一规则；换乘是否接得上仍由搜索器在实际停站上判断。

use std::collections::HashMap;

use crate::service_calendar::base_code;
use crate::snapshot_identity::{is_train_code_line, split_crlf_lines, station_key_of};
use crate::text::parse_hm;

/// 一条按站发车记录；`dep_min` 是相对服务日 00:00 的绝对分钟。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StationDeparture {
    pub service_date: String,
    pub station_name: String,
    pub station_code: String,
    pub train_code: String,
    pub dep_min: i32,
    pub stop_seq: usize,
    pub cancelled: bool,
}

#[derive(Debug, Clone)]
struct ParsedStop {
    name: String,
    dep_abs: i32,
}

#[derive(Debug, Clone)]
struct ParsedTrain {
    code: String,
    cancelled: bool,
    stops: Vec<ParsedStop>,
}

/// 索引与查询共用同一个站名键，避免“甲”和“甲站”被当成两个站。
pub fn index_station_name(raw: &str) -> String {
    station_key_of(raw)
}

/// 解析一份整日快照，产出该服务日的按站发车行。
///
/// 终点站没有发车，不进入索引；停运车保留标记，由查询方决定是否展示。
/// 解析失败的行直接跳过，不影响其他车次。
pub fn parse_station_departures(
    service_date: &str,
    text: &str,
    station_codes: &HashMap<String, String>,
) -> Vec<StationDeparture> {
    if !crate::dated_snapshots::is_iso_date(service_date) {
        return Vec::new();
    }
    let mut result = Vec::new();
    let mut current: Option<ParsedTrain> = None;
    let mut next_cancelled = false;

    let flush = |current: &mut Option<ParsedTrain>, result: &mut Vec<StationDeparture>| {
        let Some(train) = current.take() else {
            return;
        };
        if train.stops.len() < 2 {
            return;
        }
        let code = base_code(&train.code);
        for (index, stop) in train.stops.iter().enumerate().take(train.stops.len() - 1) {
            if stop.name.is_empty() || stop.dep_abs < 0 {
                continue;
            }
            let name = index_station_name(&stop.name);
            if name.is_empty() {
                continue;
            }
            result.push(StationDeparture {
                service_date: service_date.to_string(),
                station_name: name.clone(),
                station_code: station_codes.get(&name).cloned().unwrap_or_default(),
                train_code: code.clone(),
                dep_min: stop.dep_abs,
                stop_seq: index,
                cancelled: train.cancelled,
            });
        }
    };

    for line in split_crlf_lines(text) {
        if line.is_empty() {
            continue;
        }
        if line.trim() == "@cancelled" {
            next_cancelled = true;
            continue;
        }
        if line.contains('\t') {
            let Some(train) = current.as_mut() else {
                continue;
            };
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() < 3 {
                continue;
            }
            let name = parts[0].trim();
            let (Some(arr), Some(dep)) = (parse_hm(parts[1]), parse_hm(parts[2])) else {
                continue;
            };
            if name.is_empty() || arr < 0 || dep < 0 {
                continue;
            }
            let dwell = (dep - arr + 1440) % 1440;
            let dep_abs = match train.stops.last() {
                None => arr + dwell,
                Some(previous) => {
                    let travel = (arr - (previous.dep_abs % 1440) + 1440) % 1440;
                    previous.dep_abs + travel + dwell
                }
            };
            train.stops.push(ParsedStop {
                name: name.to_string(),
                dep_abs,
            });
            continue;
        }
        if !is_train_code_line(line) {
            continue;
        }
        flush(&mut current, &mut result);
        current = Some(ParsedTrain {
            code: line.trim().to_uppercase(),
            cancelled: next_cancelled,
            stops: Vec::new(),
        });
        next_cancelled = false;
    }
    flush(&mut current, &mut result);
    result
}

/// 解析每趟车的终到站名，键为基本车次；终点站不在按站发车索引里。
pub fn parse_train_terminals(text: &str) -> HashMap<String, String> {
    let mut result = HashMap::new();
    let mut code = String::new();
    let mut last = String::new();
    let flush = |code: &str, last: &str, result: &mut HashMap<String, String>| {
        if code.is_empty() || last.is_empty() {
            return;
        }
        let name = index_station_name(last);
        if !name.is_empty() {
            result.insert(code.to_string(), name);
        }
    };
    for line in split_crlf_lines(text) {
        if line.is_empty() {
            continue;
        }
        if line.contains('\t') {
            let name = line.split('\t').next().unwrap_or("").trim();
            if !code.is_empty() && !name.is_empty() {
                last = name.to_string();
            }
            continue;
        }
        let text_line = line.trim();
        if text_line.starts_with('@') || !is_train_code_line(text_line) {
            continue;
        }
        flush(&code, &last, &mut result);
        code = base_code(&text_line.to_uppercase());
        last.clear();
    }
    flush(&code, &last, &mut result);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexes_departures_with_cancelled_and_suffixes() {
        let text = "离线数据版本：test\r\n\
                    开行日期：2026/12/07\r\n\
                    共计2趟\r\n\
                    \r\n\
                    @cancelled\r\n\
                    G1\r\n\
                    甲站\t08:00\t08:00\r\n\
                    丙站\t10:00\t10:00\r\n\
                    \r\n\
                    G2\r\n\
                    甲站\t09:00\t09:00\r\n\
                    乙站\t09:30\t09:30\r\n\
                    丙站\t11:00\t11:00\r\n";
        let codes = HashMap::from([("甲".to_string(), "JIA".to_string())]);
        let rows = parse_station_departures("2026-12-07", text, &codes);
        assert_eq!(
            rows.iter()
                .filter(|row| row.station_name == "甲")
                .map(|row| (row.train_code.as_str(), row.dep_min, row.cancelled))
                .collect::<Vec<_>>(),
            vec![("G1", 8 * 60, true), ("G2", 9 * 60, false)]
        );
        assert_eq!(rows[0].station_code, "JIA");
        assert_eq!(
            rows.iter()
                .find(|row| row.station_name == "乙")
                .map(|row| row.dep_min),
            Some(9 * 60 + 30)
        );
        // 终点站没有发车，不进入索引。
        assert!(!rows.iter().any(|row| row.station_name == "丙"));
    }

    #[test]
    fn carries_departure_time_across_midnight() {
        let text = "G1\n甲站\t23:30\t23:30\n乙站\t00:30\t00:40\n丙站\t02:00\t02:00\n";
        let rows = parse_station_departures("2026-12-07", text, &HashMap::new());
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].dep_min, 23 * 60 + 30);
        assert_eq!(rows[1].dep_min, 24 * 60 + 40);
    }

    #[test]
    fn reads_terminals_for_completeness_checks() {
        let text = "G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00\n";
        assert_eq!(
            parse_train_terminals(text).get("G1").map(String::as_str),
            Some("乙")
        );
    }
}
