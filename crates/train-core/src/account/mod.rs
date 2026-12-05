//! 12306 本人未出行订单的只读解析与提醒生成。
//!
//! 只保留车次、日期、站名和席别等展示字段；乘车人、证件、手机号、
//! ticket_no 与 allEncStr 等敏感字段在构造新对象时全部丢弃。

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::dated_snapshots::add_days_iso;

pub const ACCOUNT_TRIP_DISCLAIMER: &str = "提醒仅供参考，不构成出行保障。若因软件缺陷（bug）、数据延迟或判断错误导致误车、漏乘或行程延误，后果由使用者自行承担；如无法接受，请使用官方 12306 App 订阅停运/晚点通知。";
pub const ACCOUNT_TRIP_MAX_ONLINE_CHECKS: usize = 6;
pub const ACCOUNT_TRIP_MIN_TRANSFER_MINUTES: i64 = 15;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountTripSegment {
    pub order_index: usize,
    pub train: String,
    pub travel_date: String,
    pub from: String,
    pub to: String,
    pub depart_time: String,
    pub arrive_time: String,
    pub arrive_date: String,
    pub status: String,
    pub seat_type: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountTripReminder {
    pub kind: String,
    pub level: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub train: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order_index: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountTripCheck {
    pub service: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delay_minutes: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub estimated: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedUpcomingTrips {
    pub trips: Vec<AccountTripSegment>,
    pub warnings: Vec<String>,
}

fn record_of(value: &Value) -> Option<&Map<String, Value>> {
    value.as_object()
}

fn text_of(value: &Value) -> String {
    if let Some(text) = value.as_str() {
        return text.trim().to_string();
    }
    if let Some(number) = value.as_number() {
        return number.to_string();
    }
    String::new()
}

fn first_text(record: &Map<String, Value>, keys: &[&str]) -> String {
    for key in keys {
        let value = record.get(*key).map(text_of).unwrap_or_default();
        if !value.is_empty() {
            return value;
        }
    }
    String::new()
}

fn first_number(record: &Map<String, Value>, keys: &[&str]) -> Option<f64> {
    for key in keys {
        let Some(raw) = record.get(*key) else {
            continue;
        };
        if raw.is_null() || raw.as_str() == Some("") {
            continue;
        }
        let value = match raw {
            Value::Number(number) => number.as_f64(),
            Value::String(text) => text.trim().parse::<f64>().ok(),
            _ => None,
        };
        if let Some(value) = value
            && value.is_finite()
        {
            return Some(value);
        }
    }
    None
}

fn date_part(value: &Value) -> String {
    let text = text_of(value);
    for index in 0..=text.len().saturating_sub(10) {
        if let Some(candidate) = text.get(index..index + 10) {
            let bytes = candidate.as_bytes();
            if bytes[..4].iter().all(u8::is_ascii_digit)
                && bytes[4] == b'-'
                && bytes[5..7].iter().all(u8::is_ascii_digit)
                && bytes[7] == b'-'
                && bytes[8..].iter().all(u8::is_ascii_digit)
                && candidate.parse::<jiff::civil::Date>().is_ok()
            {
                return candidate.to_string();
            }
        }
    }
    String::new()
}

fn time_part(value: &Value) -> String {
    let text = text_of(value);
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        let previous_is_digit = index > 0 && bytes[index - 1].is_ascii_digit();
        if !previous_is_digit && bytes[index].is_ascii_digit() {
            let hour_end = if index + 1 < bytes.len() && bytes[index + 1].is_ascii_digit() {
                index + 2
            } else {
                index + 1
            };
            if hour_end < bytes.len()
                && bytes[hour_end] == b':'
                && hour_end + 2 < bytes.len()
                && bytes[hour_end + 1].is_ascii_digit()
                && bytes[hour_end + 2].is_ascii_digit()
            {
                let hour = text[index..hour_end].parse::<u32>().unwrap_or(99);
                let minute = text[hour_end + 1..hour_end + 3]
                    .parse::<u32>()
                    .unwrap_or(99);
                if hour <= 23 && minute <= 59 {
                    return format!("{hour:02}:{minute:02}");
                }
            }
        }
        index += 1;
    }
    String::new()
}

fn looks_like_order(value: &Value) -> bool {
    let Some(row) = record_of(value) else {
        return false;
    };
    row.get("tickets").is_some_and(Value::is_array)
        || row.contains_key("ticketList")
        || row.contains_key("ticketDTOList")
        || row.contains_key("sequence_no")
}

fn find_order_array(value: &Value, depth: usize) -> Option<&Vec<Value>> {
    if depth > 5 {
        return None;
    }
    if let Some(items) = value.as_array() {
        if !items.is_empty() && items.iter().all(looks_like_order) {
            return Some(items);
        }
        for item in items {
            if let Some(found) = find_order_array(item, depth + 1) {
                return Some(found);
            }
        }
        return None;
    }
    let row = record_of(value)?;
    for key in [
        "OrderDTOList",
        "orderDTOList",
        "orders",
        "result",
        "data",
        "rows",
        "list",
    ] {
        if let Some(found) = row
            .get(key)
            .and_then(|item| find_order_array(item, depth + 1))
        {
            return Some(found);
        }
    }
    None
}

fn find_ticket_array(order: &Map<String, Value>) -> &[Value] {
    for key in ["tickets", "ticketList", "ticketDTOList", "ticketDTOS"] {
        if let Some(items) = order.get(key).and_then(Value::as_array) {
            return items;
        }
    }
    order
        .get("tickets")
        .and_then(|value| find_order_array(value, 0))
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn is_inactive_ticket(status: &str) -> bool {
    ["退票", "已退", "改签", "已改", "已作废", "已失效"]
        .iter()
        .any(|marker| status.contains(marker))
}

fn service_date_of(ticket: &Map<String, Value>, train: &Map<String, Value>) -> String {
    let ticket_date = date_part(&Value::String(first_text(
        ticket,
        &["train_date", "start_train_date", "travel_date"],
    )));
    if !ticket_date.is_empty() {
        return ticket_date;
    }
    let train_date = date_part(&Value::String(first_text(
        train,
        &["train_date", "start_train_date"],
    )));
    if !train_date.is_empty() {
        return train_date;
    }
    date_part(&Value::String(first_text(
        ticket,
        &["start_time", "depart_time"],
    )))
}

fn normalized_trip(
    ticket: &Map<String, Value>,
    order: &Map<String, Value>,
    order_index: usize,
) -> Option<AccountTripSegment> {
    let train = ticket
        .get("stationTrainDTO")
        .or_else(|| ticket.get("station_train_dto"))
        .and_then(record_of)
        .cloned()
        .unwrap_or_default();
    let train_code = {
        let ticket_train = first_text(&train, &["station_train_code", "train_code", "trainCode"]);
        if ticket_train.is_empty() {
            first_text(ticket, &["station_train_code", "train_code", "trainCode"])
        } else {
            ticket_train
        }
    };
    let travel_date = service_date_of(ticket, &train);
    let from = {
        let value = first_text(
            ticket,
            &[
                "from_station_name",
                "from_station",
                "start_station_name",
                "start_station",
            ],
        );
        if value.is_empty() {
            first_text(&train, &["from_station_name", "start_station_name"])
        } else {
            value
        }
    };
    let to = {
        let value = first_text(
            ticket,
            &[
                "to_station_name",
                "to_station",
                "end_station_name",
                "end_station",
            ],
        );
        if value.is_empty() {
            first_text(&train, &["to_station_name", "end_station_name"])
        } else {
            value
        }
    };
    let depart_time = {
        let value = time_part(&Value::String(first_text(
            ticket,
            &["start_time", "depart_time"],
        )));
        if value.is_empty() {
            time_part(&Value::String(first_text(
                &train,
                &["start_time", "depart_time"],
            )))
        } else {
            value
        }
    };
    let arrive_time = {
        let value = time_part(&Value::String(first_text(
            ticket,
            &["arrive_time", "end_time"],
        )));
        if value.is_empty() {
            time_part(&Value::String(first_text(
                &train,
                &["arrive_time", "end_time"],
            )))
        } else {
            value
        }
    };
    let status = {
        let value = first_text(
            ticket,
            &["ticket_status_name", "status_name", "ticket_status"],
        );
        if value.is_empty() {
            first_text(order, &["order_status_name", "status_name", "order_status"])
        } else {
            value
        }
    };
    if train_code.is_empty()
        || travel_date.is_empty()
        || from.is_empty()
        || to.is_empty()
        || depart_time.is_empty()
    {
        return None;
    }
    if is_inactive_ticket(&status) {
        return None;
    }
    let mut arrive_date = {
        let value = date_part(&Value::String(first_text(
            ticket,
            &["arrive_train_date", "arrive_date", "end_train_date"],
        )));
        if value.is_empty() {
            date_part(&Value::String(first_text(
                &train,
                &["arrive_train_date", "arrive_date"],
            )))
        } else {
            value
        }
    };
    if arrive_date.is_empty() && !arrive_time.is_empty() {
        let day_diff = first_number(
            ticket,
            &["arrive_day_diff", "arriveDayDiff", "day_difference"],
        )
        .or_else(|| {
            first_number(
                &train,
                &["arrive_day_diff", "arriveDayDiff", "day_difference"],
            )
        });
        let days = day_diff
            .map(|value| value.trunc().clamp(0.0, 4.0) as i32)
            .unwrap_or(if arrive_time < depart_time { 1 } else { 0 });
        arrive_date = add_days_iso(&travel_date, days);
    }
    Some(AccountTripSegment {
        order_index,
        train: train_code.to_uppercase(),
        travel_date: travel_date.clone(),
        from,
        to,
        depart_time,
        arrive_time,
        arrive_date: if arrive_date.is_empty() {
            travel_date
        } else {
            arrive_date
        },
        status,
        seat_type: first_text(ticket, &["seat_type_name", "seatTypeName", "seat_type"]),
    })
}

/// 解析订单列表；同订单内多张同车同区间票只保留一段。
pub fn parse_upcoming_orders(payload: &Value) -> ParsedUpcomingTrips {
    let Some(orders) = find_order_array(payload, 0) else {
        return ParsedUpcomingTrips::default();
    };
    let mut trips = Vec::new();
    let mut warnings = Vec::new();
    let mut seen = HashSet::new();
    for (index, value) in orders.iter().enumerate() {
        let Some(order) = record_of(value) else {
            continue;
        };
        let tickets = find_ticket_array(order);
        if tickets.is_empty() {
            continue;
        }
        for raw in tickets {
            let Some(ticket) = record_of(raw) else {
                continue;
            };
            let Some(trip) = normalized_trip(ticket, order, index + 1) else {
                continue;
            };
            let key = format!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}",
                trip.order_index,
                trip.train,
                trip.travel_date,
                trip.from,
                trip.to,
                trip.depart_time,
                trip.arrive_time
            );
            if !seen.insert(key) {
                continue;
            }
            trips.push(trip);
        }
    }
    if !orders.is_empty() && trips.is_empty() {
        warnings.push("12306 返回了订单，但没有可展示的未出行车票".to_string());
    }
    ParsedUpcomingTrips { trips, warnings }
}

pub fn trip_check_key(trip: &AccountTripSegment) -> String {
    format!(
        "{}\t{}\t{}\t{}",
        trip.train, trip.travel_date, trip.from, trip.to
    )
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month_index = (month + 9) % 12;
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn local_minutes(date: &str, time: &str) -> Option<i64> {
    let parsed = date.parse::<jiff::civil::Date>().ok()?;
    let (hours, minutes) = time.split_once(':')?;
    if hours.len() != 2 || minutes.len() != 2 {
        return None;
    }
    let hours = hours.parse::<i64>().ok()?;
    let minutes = minutes.parse::<i64>().ok()?;
    if hours > 23 || minutes > 59 {
        return None;
    }
    Some(
        days_from_civil(
            parsed.year() as i64,
            parsed.month() as i64,
            parsed.day() as i64,
        ) * 1_440
            + hours * 60
            + minutes,
    )
}

fn station_key(value: &str) -> &str {
    let trimmed = value.trim();
    trimmed.strip_suffix('站').unwrap_or(trimmed)
}

fn reminder(
    kind: &str,
    level: &str,
    message: String,
    trip: &AccountTripSegment,
) -> AccountTripReminder {
    AccountTripReminder {
        kind: kind.to_string(),
        level: level.to_string(),
        message,
        train: Some(trip.train.clone()),
        order_index: Some(trip.order_index),
    }
}

/// 根据本地开行状态与在线正晚点生成提醒。换乘只分析同一订单内、同站接续的票。
pub fn build_trip_reminders(
    trips: &[AccountTripSegment],
    checks: &HashMap<String, AccountTripCheck>,
    min_transfer_minutes: i64,
) -> Vec<AccountTripReminder> {
    let mut reminders = Vec::new();
    let mut groups: Vec<(usize, Vec<&AccountTripSegment>)> = Vec::new();
    for trip in trips {
        if let Some((_, list)) = groups
            .iter_mut()
            .find(|(order_index, _)| *order_index == trip.order_index)
        {
            list.push(trip);
        } else {
            groups.push((trip.order_index, vec![trip]));
        }
    }

    for trip in trips {
        let check = checks.get(&trip_check_key(trip));
        if trip.status.contains("停运") || trip.status.contains("已取消") {
            reminders.push(reminder(
                "cancelled",
                "danger",
                format!(
                    "{} {} 的订单/车票状态为“{}”，请立即核对 12306 官方通知。",
                    trip.train,
                    trip.travel_date,
                    if trip.status.is_empty() {
                        "异常"
                    } else {
                        trip.status.as_str()
                    }
                ),
                trip,
            ));
        } else if check.is_some_and(|value| value.service == "stopped") {
            reminders.push(reminder(
                "cancelled",
                "danger",
                format!(
                    "12306 开行状态显示 {}（{}）已停运，请立即核对订单和车站公告。",
                    trip.train, trip.travel_date
                ),
                trip,
            ));
        } else if check.is_some_and(|value| value.service == "notFound") {
            reminders.push(reminder(
                "cancelled",
                "warning",
                format!(
                    "12306 未查到 {}（{}）当日的开行/余票信息，可能停运、改点或尚未开售，请以官方订单为准。",
                    trip.train, trip.travel_date
                ),
                trip,
            ));
        }

        if let Some(delay) = check.and_then(|value| value.delay_minutes)
            && delay > 0
        {
            let expected = check
                .and_then(|value| value.expected_time.as_deref())
                .map(|time| {
                    let estimated = if check.and_then(|value| value.estimated) == Some(true) {
                        "预计"
                    } else {
                        ""
                    };
                    format!("，最新{estimated}时刻 {time}")
                })
                .unwrap_or_default();
            reminders.push(reminder(
                "delay",
                "warning",
                format!(
                    "{} 当前晚点 {} 分钟{}；请以车站广播和 12306 为准。",
                    trip.train, delay, expected
                ),
                trip,
            ));
        }
    }

    for (_, mut list) in groups {
        list.sort_by_key(|trip| local_minutes(&trip.travel_date, &trip.depart_time).unwrap_or(0));
        for pair in list.windows(2) {
            let first = pair[0];
            let second = pair[1];
            if station_key(&first.to) != station_key(&second.from) {
                continue;
            }
            let Some(arrival) = local_minutes(&first.arrive_date, &first.arrive_time) else {
                continue;
            };
            let Some(departure) = local_minutes(&second.travel_date, &second.depart_time) else {
                continue;
            };
            let gap = departure - arrival;
            if !(0..=24 * 60).contains(&gap) {
                continue;
            }
            let min_transfer = min_transfer_minutes.clamp(1, 180);
            let delay = checks
                .get(&trip_check_key(first))
                .and_then(|check| check.delay_minutes)
                .unwrap_or(0)
                .max(0);
            if gap < min_transfer {
                reminders.push(reminder(
                    "transfer",
                    "danger",
                    format!(
                        "在 {} 的联程换乘只有 {} 分钟，低于 {} 分钟；请核对同站换乘通道和官方检票时间。",
                        first.to, gap, min_transfer
                    ),
                    second,
                ));
            } else if delay > 0 && gap - delay < min_transfer {
                reminders.push(reminder(
                    "transfer",
                    "danger",
                    format!(
                        "{} 已晚点 {} 分钟，{} 的换乘余量只剩 {} 分钟，可能接不上 {}。",
                        first.train,
                        delay,
                        first.to,
                        gap - delay,
                        second.train
                    ),
                    second,
                ));
            }
        }
    }

    reminders
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn order_payload() -> Value {
        json!({
            "status": true,
            "data": {
                "OrderDTOList": [{
                    "sequence_no": "secret-sequence",
                    "order_date": "2026-11-20 10:00:00",
                    "order_status_name": "已支付",
                    "tickets": [{
                        "stationTrainDTO": {
                            "station_train_code": "G1",
                            "from_station_name": "北京南",
                            "to_station_name": "上海虹桥",
                            "train_date": "2026-12-02",
                            "start_time": "09:00",
                            "arrive_time": "13:30"
                        },
                        "passengerDTO": {
                            "passenger_name": "张三",
                            "passenger_id_no": "110101199001011234",
                            "mobile_no": "13800000000",
                            "allEncStr": "secret-passenger"
                        },
                        "ticket_no": "E123456",
                        "train_date": "2026-12-02",
                        "start_time": "09:00",
                        "arrive_time": "13:30",
                        "from_station_name": "北京南",
                        "to_station_name": "上海虹桥",
                        "ticket_status_name": "已支付",
                        "seat_type_name": "二等座"
                    }, {
                        "stationTrainDTO": {
                            "station_train_code": "G1",
                            "from_station_name": "北京南",
                            "to_station_name": "上海虹桥",
                            "train_date": "2026-12-02",
                            "start_time": "09:00",
                            "arrive_time": "13:30"
                        },
                        "passengerDTO": {
                            "passenger_name": "李四",
                            "passenger_id_no": "110101199001015678"
                        },
                        "ticket_no": "E654321",
                        "train_date": "2026-12-02",
                        "start_time": "09:00",
                        "arrive_time": "13:30",
                        "from_station_name": "北京南",
                        "to_station_name": "上海虹桥",
                        "ticket_status_name": "已支付",
                        "seat_type_name": "二等座"
                    }]
                }]
            }
        })
    }

    fn base_trip() -> AccountTripSegment {
        AccountTripSegment {
            order_index: 1,
            train: "G1".to_string(),
            travel_date: "2026-12-02".to_string(),
            from: "北京南".to_string(),
            to: "南京南".to_string(),
            depart_time: "09:00".to_string(),
            arrive_time: "12:00".to_string(),
            arrive_date: "2026-12-02".to_string(),
            status: "已支付".to_string(),
            seat_type: "二等座".to_string(),
        }
    }

    #[test]
    fn keeps_display_fields_and_dedupes_passengers_in_one_order() {
        let parsed = parse_upcoming_orders(&order_payload());
        assert_eq!(parsed.trips.len(), 1);
        assert_eq!(
            parsed.trips[0],
            AccountTripSegment {
                order_index: 1,
                train: "G1".to_string(),
                travel_date: "2026-12-02".to_string(),
                from: "北京南".to_string(),
                to: "上海虹桥".to_string(),
                depart_time: "09:00".to_string(),
                arrive_time: "13:30".to_string(),
                arrive_date: "2026-12-02".to_string(),
                status: "已支付".to_string(),
                seat_type: "二等座".to_string(),
            }
        );
        let serialized = serde_json::to_string(&parsed).unwrap();
        for secret in [
            "secret-sequence",
            "张三",
            "李四",
            "110101199001011234",
            "13800000000",
            "E123456",
            "secret-passenger",
        ] {
            assert!(!serialized.contains(secret), "leaked {secret}");
        }
    }

    #[test]
    fn empty_payload_has_no_trips_and_overnight_arrival_rolls_date() {
        assert!(parse_upcoming_orders(&json!({})).trips.is_empty());
        let parsed = parse_upcoming_orders(&json!({
            "data": {
                "OrderDTOList": [{
                    "tickets": [{
                        "station_train_code": "K1",
                        "train_date": "2026-12-02",
                        "start_time": "23:00",
                        "arrive_time": "01:10",
                        "from_station_name": "广州",
                        "to_station_name": "长沙",
                        "ticket_status_name": "已支付"
                    }]
                }]
            }
        }));
        assert_eq!(parsed.trips[0].arrive_date, "2026-12-03");
    }

    fn checks_for(
        trips: &[(&AccountTripSegment, AccountTripCheck)],
    ) -> HashMap<String, AccountTripCheck> {
        trips
            .iter()
            .map(|(trip, check)| (trip_check_key(trip), check.clone()))
            .collect()
    }

    #[test]
    fn generates_cancelled_delay_and_short_transfer_reminders() {
        let first = base_trip();
        let second = AccountTripSegment {
            train: "G2".to_string(),
            from: "南京南".to_string(),
            to: "上海虹桥".to_string(),
            depart_time: "12:10".to_string(),
            arrive_time: "13:30".to_string(),
            ..base_trip()
        };
        let stopped = AccountTripSegment {
            order_index: 2,
            train: "G9".to_string(),
            travel_date: "2026-12-03".to_string(),
            status: "已停运".to_string(),
            ..base_trip()
        };
        let checks = checks_for(&[
            (
                &first,
                AccountTripCheck {
                    service: "running".to_string(),
                    delay_minutes: Some(10),
                    expected_time: Some("09:10".to_string()),
                    estimated: Some(true),
                    message: None,
                },
            ),
            (
                &second,
                AccountTripCheck {
                    service: "notFound".to_string(),
                    ..AccountTripCheck::default()
                },
            ),
        ]);
        let reminders = build_trip_reminders(
            &[first, second, stopped],
            &checks,
            ACCOUNT_TRIP_MIN_TRANSFER_MINUTES,
        );
        let kinds: Vec<&str> = reminders.iter().map(|item| item.kind.as_str()).collect();
        assert!(kinds.contains(&"cancelled"));
        assert!(kinds.contains(&"delay"));
        let transfers: Vec<&AccountTripReminder> = reminders
            .iter()
            .filter(|item| item.kind == "transfer")
            .collect();
        assert_eq!(transfers.len(), 1);
        assert!(transfers[0].message.contains("只有 10 分钟"));
    }

    #[test]
    fn only_same_order_same_station_continuations_count_as_transfers() {
        let first = base_trip();
        let other_order = AccountTripSegment {
            order_index: 2,
            train: "G2".to_string(),
            from: "南京南".to_string(),
            to: "上海虹桥".to_string(),
            depart_time: "12:05".to_string(),
            ..base_trip()
        };
        let different_station = AccountTripSegment {
            order_index: 3,
            train: "G3".to_string(),
            from: "南京".to_string(),
            to: "上海虹桥".to_string(),
            depart_time: "12:05".to_string(),
            ..base_trip()
        };
        let reminders = build_trip_reminders(
            &[first, other_order, different_station],
            &HashMap::new(),
            ACCOUNT_TRIP_MIN_TRANSFER_MINUTES,
        );
        assert!(reminders.is_empty());
    }
}
