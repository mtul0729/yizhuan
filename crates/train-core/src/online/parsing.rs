use std::collections::{HashMap, HashSet};

use super::{
    OnlinePunctuality, ParsedTicketRow, SeatDiscount, TicketPrice, TicketSeat,
    normalize_online_compare_train_code,
};

fn seat_name_for_code(code: &str) -> Option<&'static str> {
    Some(match code {
        "9" | "A9" => "商务座",
        "P" => "特等座",
        "M" => "一等座",
        "O" => "二等座",
        "6" | "A6" => "高级软卧",
        "4" | "A4" => "软卧",
        "3" | "A3" => "硬卧",
        "2" | "A2" | "1" | "A1" => "硬座",
        "F" | "D" => "动卧",
        "WZ" | "W" => "无座",
        _ => return None,
    })
}

/// 解析余票行字段 `54`：每 5 个字符一组，席别码 + 四位百分比。
pub fn parse_seat_discounts(value: &str) -> Vec<SeatDiscount> {
    let chars = value.chars().collect::<Vec<_>>();
    let mut seen = HashSet::new();
    let mut discounts = Vec::new();
    let mut index = 0;
    while index + 5 <= chars.len() {
        let code = chars[index].to_string();
        let ratio_text = chars[index + 1..index + 5].iter().collect::<String>();
        if let Some(seat) = seat_name_for_code(&code)
            && let Ok(ratio) = ratio_text.parse::<f64>()
            && ratio > 0.0
        {
            let discount = ratio.round() / 10.0;
            if discount < 10.0 && seen.insert(seat) {
                discounts.push(SeatDiscount {
                    seat: seat.to_string(),
                    discount,
                });
            }
        }
        index += 5;
    }
    discounts
}

/// 把折扣合并进席别；未标注折扣的席别保持原样。
pub fn attach_discounts(items: &mut [TicketSeat], discounts: &[SeatDiscount]) {
    if discounts.is_empty() {
        return;
    }
    let by_seat = discounts
        .iter()
        .map(|item| (item.seat.as_str(), item.discount))
        .collect::<HashMap<_, _>>();
    for item in items {
        if let Some(discount) = by_seat.get(item.seat.as_str()) {
            item.discount = Some(*discount);
        }
    }
}

/// 解析单条 `|` 分隔的余票记录；短行返回 `None`。
pub fn parse_ticket_row(row: &str) -> Option<ParsedTicketRow> {
    let fields = row.split('|').collect::<Vec<_>>();
    if fields.len() < 34 {
        return None;
    }
    let train = fields[3].trim().to_ascii_uppercase();
    let train_no = fields[2].trim().to_string();
    if train.is_empty() || train_no.is_empty() {
        return None;
    }
    let mut seats = Vec::new();
    for (index, seat) in [
        (20, "优选一等座"),
        (21, "高级软卧"),
        (23, "软卧"),
        (24, "软座"),
        (25, "特等座"),
        (26, "无座"),
        (27, "一等卧"),
        (28, "硬卧"),
        (29, "硬座"),
        (30, "二等座"),
        (31, "一等座"),
        (32, "商务座"),
        (33, "动卧"),
    ] {
        let value = fields.get(index).map_or("", |value| value.trim());
        if !value.is_empty() && value != "--" {
            seats.push(TicketSeat {
                seat: seat.to_string(),
                count: value.to_string(),
                price: None,
                discount: None,
            });
        }
    }
    Some(ParsedTicketRow {
        train,
        train_no,
        from_code: fields[6].trim().to_string(),
        to_code: fields[7].trim().to_string(),
        from_station_no: fields[16].trim().to_string(),
        to_station_no: fields[17].trim().to_string(),
        seat_types: if fields.get(35).map_or("", |value| value.trim()).is_empty() {
            fields.get(34).map_or("", |value| value.trim()).to_string()
        } else {
            fields[35].trim().to_string()
        },
        exchange: fields.get(36).map_or("", |value| value.trim()) == "1",
        discounts: parse_seat_discounts(fields.get(54).map_or("", |value| value.trim())),
        depart_time: fields[8].trim().to_string(),
        arrive_time: fields[9].trim().to_string(),
        seats,
    })
}

/// 从余票 JSON 中找出目标车次；缺 `data.result` 视为协议错误。
pub fn parse_ticket_payload(
    payload: &serde_json::Value,
    train: &str,
) -> Result<Option<ParsedTicketRow>, String> {
    parse_ticket_payload_with_aliases(payload, train, &[])
}

/// 同 `parse_ticket_payload`，但接受双编号别名；返回 12306 实际行。
pub fn parse_ticket_payload_with_aliases(
    payload: &serde_json::Value,
    train: &str,
    aliases: &[String],
) -> Result<Option<ParsedTicketRow>, String> {
    let Some(rows) = payload
        .get("data")
        .and_then(|data| data.get("result"))
        .and_then(serde_json::Value::as_array)
    else {
        return Err("12306 余票接口没有返回 data.result".to_string());
    };
    let mut wanted = HashSet::new();
    wanted.insert(normalize_online_compare_train_code(train));
    for alias in aliases {
        wanted.insert(normalize_online_compare_train_code(alias));
    }
    for row in rows {
        let Some(row) = row.as_str() else {
            continue;
        };
        if let Some(parsed) = parse_ticket_row(row)
            && wanted.contains(&normalize_online_compare_train_code(&parsed.train))
        {
            return Ok(Some(parsed));
        }
    }
    Ok(None)
}

/// `¥1744.0` 是元，`17440` 是角；统一换算成元并保留一位小数。
pub fn parse_price_value(value: &serde_json::Value) -> Option<f64> {
    if let Some(number) = value.as_f64() {
        return (number.is_finite() && number > 0.0).then_some(number);
    }
    let text = value.as_str()?.trim();
    let text = text.trim_start_matches(['¥', '￥']);
    if text.is_empty() {
        return None;
    }
    let numeric = text.parse::<f64>().ok()?;
    if !numeric.is_finite() || numeric <= 0.0 {
        return None;
    }
    let yuan = if text.contains('.') {
        numeric
    } else {
        numeric / 10.0
    };
    Some((yuan * 10.0).round() / 10.0)
}

/// 解析票价接口的 `data`；只保留能映射到席别名的价格。
pub fn parse_ticket_price_payload(payload: &serde_json::Value) -> Result<Vec<TicketPrice>, String> {
    let Some(data) = payload.get("data").and_then(serde_json::Value::as_object) else {
        return Err("12306 票价接口没有返回 data".to_string());
    };
    let mut seen = HashSet::new();
    let mut prices = Vec::new();
    for (code, value) in data {
        let Some(seat) = seat_name_for_code(code) else {
            continue;
        };
        if seen.contains(seat) {
            continue;
        }
        if let Some(price) = parse_price_value(value) {
            seen.insert(seat);
            prices.push(TicketPrice {
                seat: seat.to_string(),
                price,
            });
        }
    }
    Ok(prices)
}

/// 把票价合并进余票席别；未报价的席别保持原样。
pub fn attach_prices(items: &mut [TicketSeat], prices: &[TicketPrice]) {
    if prices.is_empty() {
        return;
    }
    let by_seat = prices
        .iter()
        .map(|item| (item.seat.as_str(), item.price))
        .collect::<HashMap<_, _>>();
    for item in items {
        if let Some(price) = by_seat.get(item.seat.as_str()) {
            item.price = Some(*price);
        }
    }
}

fn unavailable_punctuality(message: &str) -> OnlinePunctuality {
    OnlinePunctuality {
        status: "unavailable".to_string(),
        delay_minutes: None,
        expected_time: None,
        expected_kind: None,
        estimated: None,
        message: Some(message.to_string()),
    }
}

pub(super) fn parse_delay_text(text: &str) -> Option<OnlinePunctuality> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(index) = trimmed.find("晚点") {
        let rest = trimmed[index + "晚点".len()..].trim_start();
        let digits = rest
            .chars()
            .take_while(char::is_ascii_digit)
            .collect::<String>();
        if !digits.is_empty() {
            return Some(OnlinePunctuality {
                status: "ok".to_string(),
                delay_minutes: digits.parse().ok(),
                expected_time: None,
                expected_kind: None,
                estimated: None,
                message: None,
            });
        }
    }
    if trimmed.contains("正点") || trimmed.contains("准点") {
        return Some(OnlinePunctuality {
            status: "ok".to_string(),
            delay_minutes: Some(0),
            expected_time: None,
            expected_kind: None,
            estimated: None,
            message: None,
        });
    }
    for (marker, kind) in [("出发时间为", "depart"), ("到达时间为", "arrive")] {
        if let Some(index) = trimmed.find(marker) {
            let rest = &trimmed[index + marker.len()..];
            if let Some(time) = parse_hhmm_prefix(rest) {
                return Some(OnlinePunctuality {
                    status: "ok".to_string(),
                    delay_minutes: None,
                    expected_time: Some(time),
                    expected_kind: Some(kind.to_string()),
                    estimated: Some(trimmed.contains("预计")),
                    message: None,
                });
            }
        }
    }
    None
}

fn parse_hhmm_prefix(text: &str) -> Option<String> {
    let text = text.trim_start();
    let mut chars = text.chars();
    let hour = chars.next()?;
    let hour2 = chars.next()?;
    let colon = chars.next()?;
    let minute = chars.next()?;
    let minute2 = chars.next()?;
    if hour.is_ascii_digit()
        && hour2.is_ascii_digit()
        && colon == ':'
        && minute.is_ascii_digit()
        && minute2.is_ascii_digit()
    {
        Some(format!("{hour}{hour2}:{minute}{minute2}"))
    } else {
        None
    }
}

/// 官方正晚点返回可能是文本、对象或数组；识别正晚点与当前时刻，其余降级。
pub fn parse_punctuality_value(value: &serde_json::Value) -> OnlinePunctuality {
    match value {
        serde_json::Value::String(text) => {
            if let Some(parsed) = parse_delay_text(text) {
                return parsed;
            }
            if text.contains("查询失败") {
                return unavailable_punctuality("12306 未查询到该车次的运行信息");
            }
            if text.contains("未查询到") || text.contains("无此车次") || text.contains("没有查询到")
            {
                return unavailable_punctuality(text.trim());
            }
            unavailable_punctuality("12306 未返回可识别的正晚点信息")
        }
        serde_json::Value::Array(items) => {
            for item in items {
                let parsed = parse_punctuality_value(item);
                if parsed.status == "ok" {
                    return parsed;
                }
            }
            unavailable_punctuality("12306 未返回可识别的正晚点信息")
        }
        serde_json::Value::Object(record) => {
            for key in ["delayMinutes", "lateMinutes", "delay"] {
                let Some(raw) = record.get(key) else {
                    continue;
                };
                let minutes = raw
                    .as_f64()
                    .or_else(|| raw.as_str().and_then(|text| text.parse::<f64>().ok()));
                if let Some(minutes) = minutes
                    && minutes.is_finite()
                    && minutes >= 0.0
                {
                    return OnlinePunctuality {
                        status: "ok".to_string(),
                        delay_minutes: Some(minutes.round() as i64),
                        expected_time: None,
                        expected_kind: None,
                        estimated: None,
                        message: None,
                    };
                }
            }
            for key in ["message", "text", "data", "status", "state", "result"] {
                if let Some(text) = record.get(key).and_then(serde_json::Value::as_str)
                    && let Some(parsed) = parse_delay_text(text)
                {
                    return parsed;
                }
            }
            unavailable_punctuality("12306 未返回可识别的正晚点信息")
        }
        _ => unavailable_punctuality("12306 未返回可识别的正晚点信息"),
    }
}

pub fn parse_train_status_payload(payload: &serde_json::Value) -> OnlinePunctuality {
    if payload.get("status").and_then(serde_json::Value::as_bool) == Some(false) {
        return unavailable_punctuality("12306 正晚点接口拒绝了本次查询");
    }
    let data = payload.get("data");
    let value = data
        .and_then(|data| data.get("message"))
        .or_else(|| data.and_then(|data| data.get("data")))
        .unwrap_or(&serde_json::Value::Null);
    parse_punctuality_value(value)
}
