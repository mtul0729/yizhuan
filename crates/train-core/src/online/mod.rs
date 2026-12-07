//! 在线增强的纯逻辑：查询校验、批量去重与展示文本。
//!
//! 核心不访问本项目 API 或 12306，只消费外壳传入的已解析结果。

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::dated_snapshots::is_iso_date;
use crate::types::{Timetable, Train};

mod format;
mod parsing;

#[cfg(test)]
mod tests;

pub use format::{format_online_result, format_seat_change_result};
pub use parsing::{
    attach_discounts, attach_prices, parse_price_value, parse_punctuality_value,
    parse_seat_discounts, parse_ticket_payload, parse_ticket_payload_with_aliases,
    parse_ticket_price_payload, parse_ticket_row, parse_train_status_payload,
};

/// 一条行程最多 4 段；结果页按唯一区间批量核验时留出更多余量。
pub const ONLINE_BATCH_MAX_SEGMENTS: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct OnlineQuery {
    pub train: String,
    pub date: String,
    pub from: String,
    pub to: String,
}

/// 车内换座使用的停站；`day_offset` 相对车次始发日，次日为 1。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlineSeatStop {
    pub station: String,
    pub day_offset: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TicketSeat {
    pub seat: String,
    pub count: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discount: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SeatDiscount {
    pub seat: String,
    pub discount: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParsedTicketRow {
    pub train: String,
    pub train_no: String,
    pub from_code: String,
    pub to_code: String,
    pub from_station_no: String,
    pub to_station_no: String,
    pub seat_types: String,
    pub exchange: bool,
    pub discounts: Vec<SeatDiscount>,
    pub depart_time: String,
    pub arrive_time: String,
    pub seats: Vec<TicketSeat>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TicketPrice {
    pub seat: String,
    pub price: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlineAvailability {
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exchange: Option<bool>,
    #[serde(default)]
    pub items: Vec<TicketSeat>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlinePunctuality {
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delay_minutes: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub estimated: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlineEnhancementResult {
    pub train: String,
    pub date: String,
    pub fetched_at: String,
    pub availability: OnlineAvailability,
    pub punctuality: OnlinePunctuality,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeatChangeSegment {
    pub train: String,
    pub date: String,
    pub from: String,
    pub to: String,
    pub availability: OnlineAvailability,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeatChangeOption {
    pub change_station: String,
    pub segments: Vec<SeatChangeSegment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_price: Option<f64>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeatChangeResult {
    pub train: String,
    pub date: String,
    pub from: String,
    pub to: String,
    pub fetched_at: String,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub options: Vec<SeatChangeOption>,
    pub warnings: Vec<String>,
}

/// 车次只接受常见字母 + 数字，避免把用户输入拼进上游路径。
pub fn normalize_online_train_code(value: &str) -> String {
    let code = value.trim().to_ascii_uppercase();
    let bytes = code.as_bytes();
    if !(2..=6).contains(&bytes.len()) || !bytes[0].is_ascii_uppercase() {
        return String::new();
    }
    if !bytes[1..].iter().all(u8::is_ascii_digit) {
        return String::new();
    }
    code
}

/// 校验并规范化查询参数；错误文本与 TypeScript `parseOnlineQuery` 对齐。
pub fn parse_online_query(
    train: &str,
    date: &str,
    from: &str,
    to: &str,
) -> Result<OnlineQuery, String> {
    let train = normalize_online_train_code(train);
    if train.is_empty() {
        return Err("train 需要形如 G1 的车次".to_string());
    }
    let date = date.trim();
    if !is_iso_date(date) {
        return Err("date 需要 YYYY-MM-DD".to_string());
    }
    let from = from.trim();
    let to = to.trim();
    if from.is_empty() || to.is_empty() {
        return Err("from 与 to 不能为空".to_string());
    }
    if from.chars().count() > 30 || to.chars().count() > 30 {
        return Err("from 与 to 过长".to_string());
    }
    if from.chars().any(is_online_forbidden_char) || to.chars().any(is_online_forbidden_char) {
        return Err("from 与 to 含非法字符".to_string());
    }
    Ok(OnlineQuery {
        train,
        date: date.to_string(),
        from: from.to_string(),
        to: to.to_string(),
    })
}

fn is_online_forbidden_char(ch: char) -> bool {
    matches!(ch, '\r' | '\n' | '\t' | '|')
}

/// 12306 比对车次时先大写，去掉 `/` 与 `[` 后缀；纯数字车次补 `N`。
pub fn normalize_online_compare_train_code(value: &str) -> String {
    let mut code = value.trim().to_ascii_uppercase();
    if let Some(index) = code.find(['/', '[']) {
        code.truncate(index);
    }
    if !code.bytes().any(|byte| byte.is_ascii_uppercase()) {
        code.insert(0, 'N');
    }
    code
}

/// 12306 用相对路径返回余票接口，只接受 `leftTicket/queryX` 形态。
pub fn normalize_left_ticket_path(value: &str) -> String {
    let path = value.trim().trim_start_matches('/');
    let Some(suffix) = path.strip_prefix("leftTicket/") else {
        return "leftTicket/queryG".to_string();
    };
    if suffix.is_empty() || !suffix.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return "leftTicket/queryG".to_string();
    }
    path.to_string()
}

/// 从余票初始化页提取 `CLeftTicketUrl`；缺失时返回 `None`。
pub fn parse_left_ticket_init(html: &str) -> Option<String> {
    let (_, rest) = html.split_once("CLeftTicketUrl")?;
    let (_, rest) = rest.split_once('=')?;
    let quote_index = rest.find(['"', '\''])?;
    let quote = rest.as_bytes()[quote_index] as char;
    let (_, rest) = rest.split_at(quote_index + 1);
    let end = rest.find(quote)?;
    Some(rest[..end].to_string())
}

/// 解析 `station_name.js`：`@缩写|站名|电报码|拼音|...`。
pub fn parse_station_name_script(text: &str) -> HashMap<String, String> {
    let mut table = HashMap::new();
    for chunk in text.split('@') {
        let fields = chunk.split('|').collect::<Vec<_>>();
        if fields.len() < 3 {
            continue;
        }
        let name = fields[1].trim();
        let code = fields[2].trim().to_ascii_uppercase();
        if name.is_empty() || code.len() != 3 || !code.bytes().all(|byte| byte.is_ascii_uppercase())
        {
            continue;
        }
        table.entry(name.to_string()).or_insert(code);
    }
    table
}

/// 站名可能有「站」后缀差异；查不到时返回 `None`。
pub fn find_station_code<'a>(table: &'a HashMap<String, String>, name: &str) -> Option<&'a str> {
    let trimmed = name.trim();
    let without_suffix = trimmed.strip_suffix('站').unwrap_or(trimmed);
    let with_suffix = if trimmed.ends_with('站') {
        trimmed.to_string()
    } else {
        format!("{trimmed}站")
    };
    table
        .get(trimmed)
        .or_else(|| table.get(without_suffix))
        .or_else(|| table.get(&with_suffix))
        .map(String::as_str)
}

pub fn online_query_key(query: &OnlineQuery) -> String {
    format!(
        "{}\t{}\t{}\t{}",
        query.train, query.date, query.from, query.to
    )
}

/// 解析批量请求后按输入顺序去重；调用方负责先完成逐段校验。
pub fn dedupe_online_queries(queries: &[OnlineQuery]) -> Vec<OnlineQuery> {
    let mut seen = std::collections::HashSet::new();
    let mut unique = Vec::new();
    for query in queries {
        if seen.insert(online_query_key(query)) {
            unique.push(query.clone());
        }
    }
    unique
}

/// 解析批量请求，按输入顺序去重；任一段不合法时整批拒绝。
pub fn parse_online_batch_payload(payload: &serde_json::Value) -> Result<Vec<OnlineQuery>, String> {
    let Some(object) = payload.as_object() else {
        return Err("请求体需要 JSON 对象".to_string());
    };
    let Some(segments) = object.get("segments").and_then(serde_json::Value::as_array) else {
        return Err("segments 需要非空数组".to_string());
    };
    if segments.is_empty() {
        return Err("segments 需要非空数组".to_string());
    }
    let mut queries = Vec::with_capacity(segments.len());
    for (index, segment) in segments.iter().enumerate() {
        let Some(record) = segment.as_object() else {
            return Err(format!("segments[{index}]: segment 需要对象"));
        };
        let mut values = [""; 4];
        for (slot, key) in values.iter_mut().zip(["train", "date", "from", "to"]) {
            let Some(raw) = record.get(key).and_then(serde_json::Value::as_str) else {
                return Err(format!("segments[{index}]: {key} 需要字符串"));
            };
            *slot = raw;
        }
        let [train, date, from, to] = values;
        let query = parse_online_query(train, date, from, to)
            .map_err(|error| format!("segments[{index}]: {error}"))?;
        queries.push(query);
    }
    let queries = dedupe_online_queries(&queries);
    if queries.len() > ONLINE_BATCH_MAX_SEGMENTS {
        return Err(format!(
            "segments 最多 {ONLINE_BATCH_MAX_SEGMENTS} 个唯一区间"
        ));
    }
    Ok(queries)
}

/// 与 TypeScript `seatAvailable` 一致：空值、无、-- 与 0 都不可售。
pub fn seat_available(item: &TicketSeat) -> bool {
    let count = item.count.trim();
    if count.is_empty() || count == "无" || count == "--" {
        return false;
    }
    if count.chars().all(|ch| ch.is_ascii_digit()) {
        return count.parse::<u64>().map(|value| value > 0).unwrap_or(false);
    }
    count == "有" || count == "充足"
}

/// 站名比较忽略首尾空白和末尾的「站」。
pub fn normalize_online_station_name(name: &str) -> String {
    let name = name.trim();
    name.strip_suffix('站').unwrap_or(name).to_string()
}

/// 在 from 与 to 之间挑最多 `max` 个切分站，优选中点附近。
///
/// 端点本身不参与；没有中途停站时返回空数组。
pub fn split_stop_candidates(
    stops: &[OnlineSeatStop],
    from: &str,
    to: &str,
    max: usize,
) -> Vec<OnlineSeatStop> {
    let target_from = normalize_online_station_name(from);
    let target_to = normalize_online_station_name(to);
    let from_index = stops
        .iter()
        .position(|stop| normalize_online_station_name(&stop.station) == target_from);
    let to_index = stops
        .iter()
        .position(|stop| normalize_online_station_name(&stop.station) == target_to);
    let (Some(from_index), Some(to_index)) = (from_index, to_index) else {
        return Vec::new();
    };
    if to_index <= from_index + 1 {
        return Vec::new();
    }
    let middle_twice = (from_index + to_index) as i64;
    let mut indices: Vec<usize> = (from_index + 1..to_index).collect();
    indices.sort_by_key(|index| ((*index as i64 * 2 - middle_twice).abs(), *index));
    indices
        .into_iter()
        .take(max)
        .map(|index| stops[index].clone())
        .collect()
}

/// 解析 `formatHmWithDay` 的“次日 / 第N天”前缀；普通时刻为 0。
pub fn stop_day_offset(value: &str) -> i32 {
    let text = value.trim();
    if let Some(rest) = text.strip_prefix("次日") {
        let _ = rest;
        return 1;
    }
    if let Some(rest) = text.strip_prefix('第')
        && let Some((days, _)) = rest.split_once('天')
        && let Ok(days) = days.parse::<i32>()
    {
        return (days - 1).max(0);
    }
    0
}

/// 同车次可能有多个日期变体；优先选乘车日对应的一份。
///
/// 与 TypeScript `pickTrain` 一致：先排除不按顺序经过 from→to 的变体，
/// 再按服务日等于查询日、早一天、其他排序。
pub fn pick_online_train<'a>(
    timetable: &'a Timetable,
    code: &str,
    date: &str,
    from: &str,
    to: &str,
) -> Option<&'a Train> {
    pick_online_train_with_aliases(timetable, code, &[], date, from, to)
}

/// 同 `pick_online_train`，但把双编号别名也视为同一趟车。
pub fn pick_online_train_with_aliases<'a>(
    timetable: &'a Timetable,
    code: &str,
    aliases: &[String],
    date: &str,
    from: &str,
    to: &str,
) -> Option<&'a Train> {
    let mut codes = std::collections::HashSet::new();
    codes.insert(code.trim().to_ascii_uppercase());
    for alias in aliases {
        let alias = alias.trim().to_ascii_uppercase();
        if !alias.is_empty() {
            codes.insert(alias);
        }
    }
    let target_from = normalize_online_station_name(from);
    let target_to = normalize_online_station_name(to);
    let previous_date = crate::dated_snapshots::add_days_iso(date, -1);
    let mut best: Option<(&Train, u8)> = None;
    for train in timetable
        .trains
        .iter()
        .filter(|train| codes.contains(&train.code.to_ascii_uppercase()))
    {
        if !target_from.is_empty() && !target_to.is_empty() {
            let from_index = train.stops.iter().position(|stop| {
                normalize_online_station_name(timetable.station_name(stop.station)) == target_from
            });
            let to_index = train.stops.iter().position(|stop| {
                normalize_online_station_name(timetable.station_name(stop.station)) == target_to
            });
            let (Some(from_index), Some(to_index)) = (from_index, to_index) else {
                continue;
            };
            if to_index <= from_index {
                continue;
            }
        }
        let score = if train.service_date == date {
            0
        } else if train.service_date == previous_date {
            1
        } else {
            2
        };
        if best.is_none_or(|(_, best_score)| score < best_score) {
            best = Some((train, score));
        }
    }
    best.map(|(train, _)| train)
}

/// 把时刻表停站转换为车内换座使用的站名与相对车次始发日的日期偏移。
pub fn online_stops_from_train(timetable: &Timetable, train: &Train) -> Vec<OnlineSeatStop> {
    let Some(first) = train.stops.first() else {
        return Vec::new();
    };
    let base_day = first.dep.div_euclid(1440);
    train
        .stops
        .iter()
        .map(|stop| OnlineSeatStop {
            station: timetable.station_name(stop.station).to_string(),
            day_offset: stop.dep.div_euclid(1440) - base_day,
        })
        .collect()
}
