use train_core::{OnlineAvailability, OnlinePunctuality, OnlineQuery, TicketSeat, seat_available};

use super::TicketPriceInput;

pub(super) fn prepend_warning(warning: String, mut warnings: Vec<String>) -> Vec<String> {
    warnings.insert(0, warning);
    warnings
}

pub(super) fn unavailable_availability(
    query: &OnlineQuery,
    reason: &str,
    message: &str,
) -> OnlineAvailability {
    OnlineAvailability {
        status: "unavailable".to_string(),
        from: Some(query.from.clone()),
        to: Some(query.to.clone()),
        reason: Some(reason.to_string()),
        exchange: None,
        items: Vec::new(),
        message: Some(message.to_string()),
    }
}

pub(super) fn price_cache_key(input: &TicketPriceInput) -> String {
    [
        input.train_no.as_str(),
        input.date.as_str(),
        input.from_station_no.as_str(),
        input.to_station_no.as_str(),
        input.seat_types.as_str(),
    ]
    .join("\t")
}

pub(super) fn safe_message(error: &str) -> String {
    let lower = error.to_ascii_lowercase();
    if lower.contains("timed out") || lower.contains("timeout") {
        "12306 请求超时".to_string()
    } else {
        error.to_string()
    }
}

pub(super) fn unavailable_punctuality(message: &str) -> OnlinePunctuality {
    OnlinePunctuality {
        status: "unavailable".to_string(),
        delay_minutes: None,
        expected_time: None,
        expected_kind: None,
        estimated: None,
        message: Some(message.to_string()),
    }
}

pub(super) fn lowest_seat_price(items: &[TicketSeat]) -> Option<f64> {
    items
        .iter()
        .filter(|item| seat_available(item))
        .filter_map(|item| item.price)
        .reduce(f64::min)
}

pub(super) fn redirect_path(location: &str) -> Option<String> {
    let location = location.trim();
    let path = if let Some(rest) = location
        .strip_prefix("https://")
        .or_else(|| location.strip_prefix("http://"))
    {
        rest.split_once('/').map(|(_, path)| format!("/{path}"))?
    } else if location.starts_with('/') {
        location.to_string()
    } else {
        format!("/otn/{location}")
    };
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let relative = path.strip_prefix("/otn/")?;
    if relative.starts_with("leftTicket/")
        && relative.len() > "leftTicket/".len()
        && relative["leftTicket/".len()..]
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric())
    {
        Some(relative.to_string())
    } else {
        None
    }
}

pub(super) fn iso_now(now_ms: i64) -> String {
    let timestamp =
        jiff::Timestamp::from_millisecond(now_ms).unwrap_or_else(|_| jiff::Timestamp::now());
    let zoned = timestamp.to_zoned_datetime(jiff::tz::TimeZone::UTC);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        zoned.year(),
        zoned.month(),
        zoned.day(),
        zoned.hour(),
        zoned.minute(),
        zoned.second(),
        zoned.millisecond()
    )
}

pub(super) fn form_encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => {
                out.push(*byte as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

pub(super) fn encode_uri(value: &str) -> String {
    let mut out = String::new();
    for byte in value.as_bytes() {
        match byte {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b';'
            | b','
            | b'/'
            | b'?'
            | b':'
            | b'@'
            | b'&'
            | b'='
            | b'+'
            | b'$'
            | b'-'
            | b'_'
            | b'.'
            | b'!'
            | b'~'
            | b'*'
            | b'\''
            | b'('
            | b')'
            | b'#' => out.push(*byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}
