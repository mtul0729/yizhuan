//! 12306 单趟停站请求：网络访问留在 CLI 外壳，核心只接收 `站名\t到\t发` 行。

use std::thread;
use std::time::Duration;

use serde_json::Value;
use train_core::{format_hm, parse_hm};

use crate::data_source::UpstreamOrigins;
use crate::http_client;
use crate::upstream_signal::HttpResponse;
use crate::urlencode::component as encode_query;

pub(crate) const DETAIL_PATH: &str = "/otn/czxx/queryByTrainNo";
const REQUEST_TIMEOUT_MS: u64 = 12_000;
const REQUEST_ATTEMPTS: usize = 3;

/// 按 12306 车次编号取沿途停站，返回与 TypeScript `fetchStops` 相同的文本行。
///
/// 请求失败只打印日志并返回空列表，让上层给出“没有返回完整停站”，
/// 与 TypeScript 的降级路径一致。
pub fn fetch_train_stops(
    origins: &UpstreamOrigins,
    train_no: &str,
    service_date: &str,
) -> Result<Vec<String>, String> {
    fetch_train_stops_with(origins, train_no, service_date, request_text, |ms| {
        thread::sleep(Duration::from_millis(ms));
    })
}

fn fetch_train_stops_with(
    origins: &UpstreamOrigins,
    train_no: &str,
    service_date: &str,
    mut request: impl FnMut(&str) -> Result<HttpResponse, String>,
    mut sleep: impl FnMut(u64),
) -> Result<Vec<String>, String> {
    if train_no.trim().is_empty() {
        return Ok(Vec::new());
    }
    let base = origins.kyfw_url(DETAIL_PATH)?;
    let url = format!(
        "{base}?train_no={}&from_station_telecode=BBB&to_station_telecode=BBB&depart_date={}",
        encode_query(train_no.trim()),
        encode_query(service_date)
    );
    let mut last_error = String::new();
    for attempt in 0..REQUEST_ATTEMPTS {
        match request(&url) {
            Ok(response) if !response.body.trim().is_empty() => {
                return Ok(parse_train_stops_json(&response.body));
            }
            Ok(_) => last_error = "12306 返回空响应".to_string(),
            Err(error) => last_error = error,
        }
        if attempt + 1 < REQUEST_ATTEMPTS {
            sleep(500 * (attempt as u64 + 1));
        }
    }
    eprintln!("12306 停站请求失败：{last_error}");
    Ok(Vec::new())
}

/// 异步版单趟停站请求；重试次数、退避与降级行为与同步版一致。
pub async fn fetch_train_stops_async(
    origins: &UpstreamOrigins,
    train_no: &str,
    service_date: &str,
) -> Result<Vec<String>, String> {
    if train_no.trim().is_empty() {
        return Ok(Vec::new());
    }
    let base = origins.kyfw_url(DETAIL_PATH)?;
    let url = format!(
        "{base}?train_no={}&from_station_telecode=BBB&to_station_telecode=BBB&depart_date={}",
        encode_query(train_no.trim()),
        encode_query(service_date)
    );
    let mut last_error = String::new();
    for attempt in 0..REQUEST_ATTEMPTS {
        match request_text_async(&url).await {
            Ok(response) if !response.body.trim().is_empty() => {
                return Ok(parse_train_stops_json(&response.body));
            }
            Ok(_) => last_error = "12306 返回空响应".to_string(),
            Err(error) => last_error = error,
        }
        if attempt + 1 < REQUEST_ATTEMPTS {
            tokio::time::sleep(Duration::from_millis(500 * (attempt as u64 + 1))).await;
        }
    }
    eprintln!("12306 停站请求失败：{last_error}");
    Ok(Vec::new())
}

fn request_text(url: &str) -> Result<HttpResponse, String> {
    crate::pacing::wait_blocking(crate::pacing::Lane::TrainStops);
    let response = http_client::shared()
        .get(url)
        .timeout(Duration::from_millis(REQUEST_TIMEOUT_MS))
        .send()
        .map_err(|error| format!("请求失败：{error}"))?;
    let response = http_client::text_response(response)?;
    crate::pacing::observe(crate::pacing::Lane::TrainStops, response.signal());
    Ok(response)
}

async fn request_text_async(url: &str) -> Result<HttpResponse, String> {
    crate::pacing::wait(crate::pacing::Lane::TrainStops).await;
    let response = http_client::shared_async()
        .get(url)
        .timeout(Duration::from_millis(REQUEST_TIMEOUT_MS))
        .send()
        .await
        .map_err(|error| format!("请求失败：{error}"))?;
    let response = http_client::text_response_async(response).await?;
    crate::pacing::observe(crate::pacing::Lane::TrainStops, response.signal());
    Ok(response)
}

/// 解析 12306 停站响应。兼容 `data.data` 包装与直接数组。
pub fn parse_train_stops_json(text: &str) -> Vec<String> {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    let Some(objects) = find_stop_array(&value) else {
        return Vec::new();
    };
    let mut lines = Vec::new();
    for object in objects {
        let Some(object) = object.as_object() else {
            continue;
        };
        let station = clean_station(json_string(object.get("station_name")));
        if station.is_empty() {
            continue;
        }
        let mut arr = parse_hm(&json_string(object.get("arrive_time")));
        let mut dep = parse_hm(&json_string(object.get("start_time")));
        match (arr, dep) {
            (None, Some(value)) => arr = Some(value),
            (Some(value), None) => dep = Some(value),
            _ => {}
        }
        let (Some(arr), Some(dep)) = (arr, dep) else {
            continue;
        };
        let dep = if dep < arr { dep + 1440 } else { dep };
        lines.push(format!(
            "{station}\t{}\t{}",
            format_hm(arr),
            format_hm(dep % 1440)
        ));
    }
    lines
}

fn find_stop_array(value: &Value) -> Option<&Vec<Value>> {
    if let Some(array) = value.as_array() {
        if array.iter().any(|item| item.get("station_name").is_some()) {
            return Some(array);
        }
        return array.iter().find_map(find_stop_array);
    }
    value.as_object()?.values().find_map(find_stop_array)
}

fn json_string(value: Option<&Value>) -> String {
    value
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string()
}

fn clean_station(raw: String) -> String {
    raw.chars()
        .filter(|ch| !ch.is_whitespace() && *ch != '[' && *ch != ']')
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn origins() -> UpstreamOrigins {
        UpstreamOrigins {
            kyfw: Some("https://kyfw.example.com".to_string()),
            ..UpstreamOrigins::default()
        }
    }

    #[test]
    fn parses_nested_stop_response_and_normalizes_times() {
        let text = r#"{
          "data": {
            "data": [
              { "station_name": "北 京[南]", "arrive_time": "", "start_time": "08:00", "stopover_time": "0" },
              { "station_name": "济南西", "arrive_time": "09:30", "start_time": "09:35", "stopover_time": "5" },
              { "station_name": "上海虹桥", "arrive_time": "13:20", "start_time": "", "stopover_time": "0" }
            ]
          },
          "messages": []
        }"#;
        assert_eq!(
            parse_train_stops_json(text),
            vec![
                "北京南\t08:00\t08:00".to_string(),
                "济南西\t09:30\t09:35".to_string(),
                "上海虹桥\t13:20\t13:20".to_string(),
            ]
        );
    }

    #[test]
    fn carries_departure_across_midnight_and_accepts_direct_array() {
        let text = r#"[
          { "station_name": "甲", "arrive_time": "23:50", "start_time": "23:55" },
          { "station_name": "乙", "arrive_time": "00:20", "start_time": "00:30" }
        ]"#;
        assert_eq!(
            parse_train_stops_json(text),
            vec![
                "甲\t23:50\t23:55".to_string(),
                "乙\t00:20\t00:30".to_string(),
            ]
        );
    }

    #[test]
    fn invalid_or_empty_response_returns_no_stops() {
        assert!(parse_train_stops_json("not json").is_empty());
        assert!(parse_train_stops_json(r#"{"data":{"data":[]}}"#).is_empty());
        assert!(parse_train_stops_json(r#"{"data":{"data":[{"station_name":""}]}}"#).is_empty());
    }

    #[test]
    fn encodes_query_values() {
        assert_eq!(encode_query("24000000G10L"), "24000000G10L");
        assert_eq!(encode_query("a b"), "a%20b");
    }

    #[test]
    fn failure_keeps_three_attempts_and_existing_backoff() {
        let mut attempts = 0;
        let mut sleeps = Vec::new();
        let result = fetch_train_stops_with(
            &origins(),
            "240000G9",
            "2026-12-07",
            |_url| {
                attempts += 1;
                Err("timeout".to_string())
            },
            |ms| sleeps.push(ms),
        )
        .unwrap();
        assert!(result.is_empty());
        assert_eq!(attempts, REQUEST_ATTEMPTS);
        assert_eq!(sleeps, vec![500, 1000]);
    }
}
