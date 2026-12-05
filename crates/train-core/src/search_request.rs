//! 产品级搜索请求：校验、默认值与引擎参数映射。
//!
//! 移植自 TypeScript `packages/core/src/searchRequest.ts`。这里只做纯数据
//! 转换，站名解析与时刻表由调用方注入；错误文本保持中文，便于 Web / CLI
//! 与桌面端直接展示。

use std::collections::HashSet;
use std::fmt;

use serde::Serialize;
use serde_json::{Map, Value};

use crate::search::{PRODUCT_ALLOWED_TYPES, SearchOptions, resolve_station};
use crate::types::Timetable;

/// 产品硬上限：超过 3 次换乘的行程容错率过低，不作为可选方案。
pub const PRODUCT_MAX_TRANSFERS: usize = 3;

/// 搜索请求校验错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchRequestError(pub String);

impl SearchRequestError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for SearchRequestError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for SearchRequestError {}

/// 三端共用的产品级查询请求。字段描述用户意图，不暴露引擎内部命名。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchRequest {
    pub max_transfers: usize,
    pub min_transfer_minutes: i32,
    pub result_limit: usize,
    /// 保留用户输入顺序，单字母大写。
    pub allowed_types: Vec<char>,
    pub banned_train_numbers: Vec<String>,
    pub earliest_departure: i32,
    pub latest_departure: i32,
    pub earliest_arrival: i32,
    pub latest_arrival: i32,
    pub arrival_must_be_same_day: bool,
    pub arrival_must_be_next_day: bool,
    pub any_departure_time: bool,
    pub include_same_city_at_origin: bool,
    /// 目的城市接受任一车站；不额外补入城接驳。
    pub include_same_city_at_destination: bool,
    pub transfer_stations: Vec<String>,
    pub must_pass_stations: Vec<String>,
    pub restrict_transfers_to_stations: bool,
    pub max_arrival_days: i32,
    pub exclude_no_hard_seat: bool,
    pub exclude_all_soft_sleeper: bool,
    pub allow_same_city_transfer: bool,
    pub start_minutes: i32,
    /// 多换乘允许隔夜衔接；默认关闭，避免慢查询。
    pub allow_overnight_transfer: bool,
}

impl Default for SearchRequest {
    fn default() -> Self {
        Self {
            max_transfers: PRODUCT_MAX_TRANSFERS,
            min_transfer_minutes: 15,
            result_limit: 50,
            allowed_types: PRODUCT_ALLOWED_TYPES.to_vec(),
            banned_train_numbers: Vec::new(),
            earliest_departure: 0,
            latest_departure: 1439,
            earliest_arrival: 0,
            latest_arrival: 1439,
            arrival_must_be_same_day: false,
            arrival_must_be_next_day: false,
            any_departure_time: false,
            include_same_city_at_origin: false,
            include_same_city_at_destination: false,
            transfer_stations: Vec::new(),
            must_pass_stations: Vec::new(),
            restrict_transfers_to_stations: false,
            max_arrival_days: 4,
            exclude_no_hard_seat: false,
            exclude_all_soft_sleeper: false,
            allow_same_city_transfer: true,
            start_minutes: -1,
            allow_overnight_transfer: false,
        }
    }
}

impl SearchRequest {
    /// 从 JSON 对象解析；缺省字段使用产品默认值，类型与范围错误保持中文提示。
    pub fn from_json(input: &Value) -> Result<Self, SearchRequestError> {
        let object = input
            .as_object()
            .ok_or_else(|| SearchRequestError::new("搜索参数需要对象"))?;
        let defaults = Self::default();
        Ok(Self {
            max_transfers: number_field(
                object,
                "maxTransfers",
                defaults.max_transfers as i64,
                0,
                PRODUCT_MAX_TRANSFERS as i64,
            )? as usize,
            min_transfer_minutes: number_field(
                object,
                "minTransferMinutes",
                defaults.min_transfer_minutes as i64,
                0,
                240,
            )?,
            result_limit: number_field(object, "resultLimit", defaults.result_limit as i64, 1, 200)?
                as usize,
            allowed_types: allowed_types_field(object)?,
            banned_train_numbers: text_list_field(
                object,
                "bannedTrainNumbers",
                &defaults.banned_train_numbers,
            )?,
            earliest_departure: number_field(
                object,
                "earliestDeparture",
                defaults.earliest_departure as i64,
                0,
                1439,
            )?,
            latest_departure: number_field(
                object,
                "latestDeparture",
                defaults.latest_departure as i64,
                0,
                1439,
            )?,
            earliest_arrival: number_field(
                object,
                "earliestArrival",
                defaults.earliest_arrival as i64,
                0,
                1439,
            )?,
            latest_arrival: number_field(
                object,
                "latestArrival",
                defaults.latest_arrival as i64,
                0,
                1439,
            )?,
            arrival_must_be_same_day: boolean_field(
                object,
                "arrivalMustBeSameDay",
                defaults.arrival_must_be_same_day,
            )?,
            arrival_must_be_next_day: boolean_field(
                object,
                "arrivalMustBeNextDay",
                defaults.arrival_must_be_next_day,
            )?,
            any_departure_time: boolean_field(
                object,
                "anyDepartureTime",
                defaults.any_departure_time,
            )?,
            include_same_city_at_origin: boolean_field(
                object,
                "includeSameCityAtOrigin",
                defaults.include_same_city_at_origin,
            )?,
            include_same_city_at_destination: boolean_field(
                object,
                "includeSameCityAtDestination",
                defaults.include_same_city_at_destination,
            )?,
            transfer_stations: text_list_field(
                object,
                "transferStations",
                &defaults.transfer_stations,
            )?,
            must_pass_stations: text_list_field(
                object,
                "mustPassStations",
                &defaults.must_pass_stations,
            )?,
            restrict_transfers_to_stations: boolean_field(
                object,
                "restrictTransfersToStations",
                defaults.restrict_transfers_to_stations,
            )?,
            max_arrival_days: number_field(
                object,
                "maxArrivalDays",
                defaults.max_arrival_days as i64,
                1,
                14,
            )?,
            exclude_no_hard_seat: boolean_field(
                object,
                "excludeNoHardSeat",
                defaults.exclude_no_hard_seat,
            )?,
            exclude_all_soft_sleeper: boolean_field(
                object,
                "excludeAllSoftSleeper",
                defaults.exclude_all_soft_sleeper,
            )?,
            allow_same_city_transfer: boolean_field(
                object,
                "allowSameCityTransfer",
                defaults.allow_same_city_transfer,
            )?,
            start_minutes: number_field(
                object,
                "startMinutes",
                defaults.start_minutes as i64,
                -1,
                10080,
            )?,
            allow_overnight_transfer: boolean_field(
                object,
                "allowOvernightTransfer",
                defaults.allow_overnight_transfer,
            )?,
        })
    }

    /// 从 JSON 文本解析。
    pub fn from_json_str(input: &str) -> Result<Self, SearchRequestError> {
        let value: Value = serde_json::from_str(input)
            .map_err(|error| SearchRequestError::new(format!("搜索参数不是合法 JSON：{error}")))?;
        Self::from_json(&value)
    }

    /// 校验，并把产品字段映射为引擎参数。每次调用都返回新的 `SearchOptions`。
    pub fn resolve(&self, data: &Timetable) -> Result<SearchOptions, SearchRequestError> {
        if self.arrival_must_be_same_day && self.arrival_must_be_next_day {
            return Err(SearchRequestError::new("到达日期不能同时勾选当天和次日"));
        }
        let transfer_stations: HashSet<usize> = station_ids(
            &self.transfer_stations,
            data,
            "换乘站",
            self.restrict_transfers_to_stations,
        )?
        .into_iter()
        .collect();
        let must_pass_stations = station_ids(&self.must_pass_stations, data, "必经站", true)?;
        let options = SearchOptions {
            max_transfers: self.max_transfers,
            min_transfer_minutes: self.min_transfer_minutes,
            top_k: self.result_limit,
            allowed_types: self.allowed_types.iter().copied().collect(),
            banned: self.banned_train_numbers.clone(),
            any_time: self.any_departure_time,
            depart_earliest: if self.any_departure_time {
                0
            } else {
                self.earliest_departure
            },
            depart_latest: if self.any_departure_time {
                1439
            } else {
                self.latest_departure
            },
            arrive_earliest: self.earliest_arrival,
            arrive_latest: self.latest_arrival,
            arrive_same_day: self.arrival_must_be_same_day,
            arrive_next_day: self.arrival_must_be_next_day,
            max_arrival_days: self.max_arrival_days,
            include_same_city_at_start: self.include_same_city_at_origin,
            include_same_city_at_destination: self.include_same_city_at_destination,
            restrict_transfers: self.restrict_transfers_to_stations,
            transfer_stations,
            must_pass_stations,
            transfer_note: self.transfer_stations.join("、"),
            bed_rules: None,
            exclude_no_hard_seat: self.exclude_no_hard_seat,
            exclude_all_soft_sleeper: self.exclude_all_soft_sleeper,
            allow_same_city_transfer: self.allow_same_city_transfer,
            allow_overnight_transfer: self.allow_overnight_transfer,
            start_minutes: self.start_minutes,
            ..SearchOptions::default()
        };
        Ok(options)
    }
}

fn number_field(
    input: &Map<String, Value>,
    name: &str,
    fallback: i64,
    min: i64,
    max: i64,
) -> Result<i32, SearchRequestError> {
    let Some(value) = input.get(name) else {
        return Ok(fallback as i32);
    };
    let integer =
        json_integer(value).ok_or_else(|| SearchRequestError::new(format!("{name} 需要整数")))?;
    if integer < min || integer > max {
        return Err(SearchRequestError::new(format!(
            "{name} 需要在 {min}–{max} 之间"
        )));
    }
    Ok(integer as i32)
}

fn json_integer(value: &Value) -> Option<i64> {
    if let Some(integer) = value.as_i64() {
        return Some(integer);
    }
    let float = value.as_f64()?;
    if !float.is_finite() || float.fract() != 0.0 {
        return None;
    }
    if float < i64::MIN as f64 || float > i64::MAX as f64 {
        return None;
    }
    Some(float as i64)
}

fn boolean_field(
    input: &Map<String, Value>,
    name: &str,
    fallback: bool,
) -> Result<bool, SearchRequestError> {
    match input.get(name) {
        None => Ok(fallback),
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => Err(SearchRequestError::new(format!("{name} 需要布尔值"))),
    }
}

fn text_list_field(
    input: &Map<String, Value>,
    name: &str,
    fallback: &[String],
) -> Result<Vec<String>, SearchRequestError> {
    let Some(value) = input.get(name) else {
        return Ok(fallback.to_vec());
    };
    let array = value
        .as_array()
        .ok_or_else(|| SearchRequestError::new(format!("{name} 需要字符串数组")))?;
    let mut result = Vec::new();
    for item in array {
        let text = item
            .as_str()
            .ok_or_else(|| SearchRequestError::new(format!("{name} 需要字符串数组")))?;
        let text = text.trim();
        if !text.is_empty() && !result.iter().any(|existing| existing == text) {
            result.push(text.to_string());
        }
    }
    Ok(result)
}

fn allowed_types_field(input: &Map<String, Value>) -> Result<Vec<char>, SearchRequestError> {
    let raw = text_list_field(
        input,
        "allowedTypes",
        &PRODUCT_ALLOWED_TYPES.map(String::from),
    )?;
    let mut result = Vec::new();
    for item in raw {
        let mut chars = item.chars();
        let first = chars.next();
        let valid = matches!(first, Some(ch) if ch.is_ascii_alphabetic()) && chars.next().is_none();
        if !valid {
            return Err(SearchRequestError::new(format!(
                "allowedTypes 需要单个车型字母，收到 {item}"
            )));
        }
        let normalized = first.unwrap().to_ascii_uppercase();
        if !result.contains(&normalized) {
            result.push(normalized);
        }
    }
    Ok(result)
}

fn station_ids(
    names: &[String],
    data: &Timetable,
    missing_label: &str,
    require_all: bool,
) -> Result<Vec<usize>, SearchRequestError> {
    let mut ids = Vec::new();
    let mut missing = Vec::new();
    for name in names {
        match resolve_station(data, name) {
            Some(id) if !ids.contains(&id) => ids.push(id),
            Some(_) => {}
            None => missing.push(name.clone()),
        }
    }
    if require_all && !missing.is_empty() {
        return Err(SearchRequestError::new(format!(
            "找不到{missing_label}：{}",
            missing.join("、")
        )));
    }
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn lookup() -> Timetable {
        let mut data = Timetable::default();
        data.new_station("北京");
        data.new_station("北京南");
        data.new_station("广州");
        data
    }

    fn ids(options: &SearchOptions) -> HashSet<String> {
        options
            .transfer_stations
            .iter()
            .map(|id| id.to_string())
            .collect()
    }

    #[test]
    fn defaults_are_product_defaults() {
        let request = SearchRequest::from_json(&json!({})).unwrap();
        assert_eq!(request.max_transfers, PRODUCT_MAX_TRANSFERS);
        assert_eq!(request.result_limit, 50);
        assert_eq!(request.max_arrival_days, 4);
        assert_eq!(request.allowed_types, PRODUCT_ALLOWED_TYPES.to_vec());

        let options = request.resolve(&lookup()).unwrap();
        assert_eq!(options.max_arrival_days, 4);
        assert_eq!(options.top_k, 50);
    }

    #[test]
    fn maps_windows_and_types() {
        let request = SearchRequest::from_json(&json!({
            "maxTransfers": 2,
            "minTransferMinutes": 8,
            "resultLimit": 12,
            "earliestDeparture": 420,
            "latestDeparture": 1080,
            "earliestArrival": 60,
            "latestArrival": 1320,
            "arrivalMustBeNextDay": true,
            "allowedTypes": ["g", "D", "G"],
            "bannedTrainNumbers": ["G1-99", " K1 "],
            "includeSameCityAtOrigin": true,
            "maxArrivalDays": 5,
            "allowSameCityTransfer": false,
            "startMinutes": 540
        }))
        .unwrap();
        let options = request.resolve(&lookup()).unwrap();
        assert_eq!(options.max_transfers, 2);
        assert_eq!(options.min_transfer_minutes, 8);
        assert_eq!(options.top_k, 12);
        assert_eq!(options.depart_earliest, 420);
        assert_eq!(options.depart_latest, 1080);
        assert_eq!(options.arrive_earliest, 60);
        assert_eq!(options.arrive_latest, 1320);
        assert!(options.arrive_next_day);
        assert_eq!(
            options.allowed_types,
            ['G', 'D'].into_iter().collect::<HashSet<_>>()
        );
        assert_eq!(options.banned, vec!["G1-99", "K1"]);
        assert!(options.include_same_city_at_start);
        assert_eq!(options.max_arrival_days, 5);
        assert!(!options.allow_same_city_transfer);
        assert_eq!(options.start_minutes, 540);
    }

    #[test]
    fn any_departure_time_overrides_window() {
        let request = SearchRequest::from_json(&json!({
            "anyDepartureTime": true,
            "earliestDeparture": 420,
            "latestDeparture": 1080
        }))
        .unwrap();
        let options = request.resolve(&lookup()).unwrap();
        assert!(options.any_time);
        assert_eq!(options.depart_earliest, 0);
        assert_eq!(options.depart_latest, 1439);
    }

    #[test]
    fn maps_same_day_arrival_and_rejects_conflicting_anchor() {
        let request = SearchRequest::from_json(&json!({
            "latestArrival": 720,
            "arrivalMustBeSameDay": true
        }))
        .unwrap();
        let options = request.resolve(&lookup()).unwrap();
        assert!(options.arrive_same_day);
        assert!(!options.arrive_next_day);

        let conflict = SearchRequest::from_json(&json!({
            "arrivalMustBeSameDay": true,
            "arrivalMustBeNextDay": true
        }))
        .unwrap();
        assert!(conflict.resolve(&lookup()).is_err());
    }

    #[test]
    fn resolves_station_suffixes_deduplicates_and_builds_note() {
        let request = SearchRequest::from_json(&json!({
            "transferStations": ["北京站", "北京火车站", "北京"],
            "mustPassStations": ["广州车站", "广州站"],
            "restrictTransfersToStations": true
        }))
        .unwrap();
        let options = request.resolve(&lookup()).unwrap();
        assert_eq!(options.transfer_stations.len(), 1);
        assert!(options.transfer_stations.contains(&0));
        assert_eq!(options.must_pass_stations, vec![2]);
        assert!(options.restrict_transfers);
        assert_eq!(options.transfer_note, "北京站、北京火车站、北京");
    }

    #[test]
    fn rejects_invalid_fields_with_chinese_messages() {
        let cases = [
            (json!({ "maxTransfers": 4 }), "maxTransfers"),
            (json!({ "resultLimit": 2.5 }), "resultLimit"),
            (json!({ "latestDeparture": 1440 }), "latestDeparture"),
            (json!({ "allowedTypes": ["GG"] }), "allowedTypes"),
            (
                json!({ "excludeAllSoftSleeper": 1 }),
                "excludeAllSoftSleeper",
            ),
            (json!({ "transferStations": "北京" }), "transferStations"),
        ];
        for (input, expected) in cases {
            let error = SearchRequest::from_json(&input).unwrap_err();
            assert!(error.to_string().contains(expected), "{error}");
        }
        let error = SearchRequest::from_json(&json!([])).unwrap_err();
        assert_eq!(error.to_string(), "搜索参数需要对象");
    }

    #[test]
    fn requires_known_station_when_restricted_or_must_pass() {
        let restricted = SearchRequest::from_json(&json!({
            "transferStations": ["不存在"],
            "restrictTransfersToStations": true
        }))
        .unwrap();
        assert_eq!(
            restricted.resolve(&lookup()).unwrap_err().to_string(),
            "找不到换乘站：不存在"
        );

        let must_pass = SearchRequest::from_json(&json!({
            "mustPassStations": ["不存在"]
        }))
        .unwrap();
        assert_eq!(
            must_pass.resolve(&lookup()).unwrap_err().to_string(),
            "找不到必经站：不存在"
        );

        let ignored = SearchRequest::from_json(&json!({
            "transferStations": ["不存在"]
        }))
        .unwrap();
        assert!(
            ignored
                .resolve(&lookup())
                .unwrap()
                .transfer_stations
                .is_empty()
        );
        assert!(ids(&ignored.resolve(&lookup()).unwrap()).is_empty());
    }
}
