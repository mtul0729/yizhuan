//! 12306 车次身份请求：网络访问留在 CLI 外壳，核心只接收 `车次 → train_no`。

use std::collections::{HashMap, HashSet};
use std::thread;
use std::time::Duration;

use serde_json::Value;
use train_core::service_calendar::base_code;

const SEARCH_URL: &str = "https://search.12306.cn/search/v1/train/search";
const REQUEST_TIMEOUT_MS: u64 = 12_000;
const REQUEST_ATTEMPTS: usize = 3;
const PREFIX_SPACING_MS: u64 = 140;
const PREFIX_LENGTHS: [usize; 3] = [2, 3, 4];

/// 一次身份补全的结果，`queries` 是实际发出的前缀请求数。
#[derive(Debug, Default)]
pub struct TrainNumberFetch {
    pub found: HashMap<String, String>,
    pub queries: usize,
}

/// 按车次前缀从 12306 搜索接口补 `train_no`，只补给定车次。
pub fn fetch_train_numbers(
    codes: &[String],
    travel_date: &str,
    budget: usize,
    log: &mut dyn FnMut(&str),
) -> HashMap<String, String> {
    fetch_train_numbers_with_usage(codes, travel_date, budget, log).found
}

/// 与 `fetch_train_numbers` 相同，但同时返回消耗的请求预算。
pub fn fetch_train_numbers_with_usage(
    codes: &[String],
    travel_date: &str,
    budget: usize,
    log: &mut dyn FnMut(&str),
) -> TrainNumberFetch {
    let mut fetch = |url: &str| request_text(url);
    let mut sleep = |ms: u64| thread::sleep(Duration::from_millis(ms));
    fetch_train_numbers_with_usage_with(codes, travel_date, budget, log, &mut fetch, &mut sleep)
}

#[cfg(test)]
fn fetch_train_numbers_with(
    codes: &[String],
    travel_date: &str,
    budget: usize,
    log: &mut dyn FnMut(&str),
    fetch: &mut dyn FnMut(&str) -> Result<String, String>,
    sleep: &mut dyn FnMut(u64),
) -> HashMap<String, String> {
    fetch_train_numbers_with_usage_with(codes, travel_date, budget, log, fetch, sleep).found
}

fn fetch_train_numbers_with_usage_with(
    codes: &[String],
    travel_date: &str,
    budget: usize,
    log: &mut dyn FnMut(&str),
    fetch: &mut dyn FnMut(&str) -> Result<String, String>,
    sleep: &mut dyn FnMut(u64),
) -> TrainNumberFetch {
    let mut found = HashMap::new();
    let wanted: HashSet<String> = codes
        .iter()
        .filter_map(|raw| {
            let code = base_code(raw);
            (!code.is_empty()).then_some(code)
        })
        .collect();
    if wanted.is_empty() || budget == 0 {
        return TrainNumberFetch { found, queries: 0 };
    }

    let day = travel_date.trim().replace('-', "");
    let mut budget = budget;
    let mut queried = 0usize;
    let mut queried_prefixes: HashSet<String> = HashSet::new();

    // 先按短前缀合并请求；没覆盖到的再逐级加长前缀，仍受总预算约束。
    for length in PREFIX_LENGTHS {
        if budget == 0 {
            break;
        }
        let mut groups: HashMap<String, Vec<String>> = HashMap::new();
        for code in &wanted {
            if found.contains_key(code) {
                continue;
            }
            let prefix: String = code
                .chars()
                .take(length.min(code.chars().count()))
                .collect();
            if queried_prefixes.contains(&prefix) {
                continue;
            }
            groups.entry(prefix).or_default().push(code.clone());
        }
        if groups.is_empty() {
            break;
        }
        let mut prefixes: Vec<(String, usize)> = groups
            .iter()
            .map(|(prefix, codes)| (prefix.clone(), codes.len()))
            .collect();
        prefixes.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));

        for (prefix, _) in prefixes {
            if budget == 0 {
                break;
            }
            budget -= 1;
            queried += 1;
            queried_prefixes.insert(prefix.clone());
            let url = format!("{SEARCH_URL}?date={day}&keyword={}", encode_query(&prefix));
            let json = get_text_with_retry(&url, log, fetch, sleep);
            if !json.is_empty() {
                for object in search_objects(&json) {
                    let code = base_code(&json_string(object.get("station_train_code")));
                    let train_no = json_string(object.get("train_no"));
                    if !code.is_empty() && !train_no.is_empty() && wanted.contains(&code) {
                        found.insert(code, train_no);
                    }
                }
            }
            if queried.is_multiple_of(20) {
                log(&format!(
                    "12306 车次身份：已查 {queried} 个前缀，补到 {} 趟",
                    found.len()
                ));
            }
            sleep(PREFIX_SPACING_MS);
        }
    }
    TrainNumberFetch {
        found,
        queries: queried,
    }
}

fn get_text_with_retry(
    url: &str,
    log: &mut dyn FnMut(&str),
    fetch: &mut dyn FnMut(&str) -> Result<String, String>,
    sleep: &mut dyn FnMut(u64),
) -> String {
    let mut last_error = String::new();
    for attempt in 0..REQUEST_ATTEMPTS {
        match fetch(url) {
            Ok(text) if !text.is_empty() => return text,
            Ok(_) => last_error.clear(),
            Err(error) => last_error = error,
        }
        if attempt + 1 == REQUEST_ATTEMPTS {
            if !last_error.is_empty() {
                log(&format!("12306 请求失败（{url}）：{last_error}"));
            }
        } else {
            sleep(500 * (attempt as u64 + 1));
        }
    }
    String::new()
}

fn request_text(url: &str) -> Result<String, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_millis(REQUEST_TIMEOUT_MS))
        .build()
        .map_err(|error| format!("请求失败：{error}"))?;
    let response = client
        .get(url)
        .send()
        .map_err(|error| format!("请求失败：{error}"))?;
    response
        .text()
        .map(|text| text.trim_start_matches('\u{feff}').to_string())
        .map_err(|error| format!("读取响应失败：{error}"))
}

fn search_objects(text: &str) -> Vec<serde_json::Map<String, Value>> {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    find_object_array(&value)
        .map(|array| array.iter().filter_map(Value::as_object).cloned().collect())
        .unwrap_or_default()
}

fn find_object_array(value: &Value) -> Option<&Vec<Value>> {
    if let Some(array) = value.as_array() {
        if array
            .iter()
            .any(|item| item.get("station_train_code").is_some())
        {
            return Some(array);
        }
        return array.iter().find_map(find_object_array);
    }
    value.as_object()?.values().find_map(find_object_array)
}

fn json_string(value: Option<&Value>) -> String {
    value
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string()
}

/// 只编码会影响查询参数的字符，保持与 TypeScript `encodeURIComponent` 一致。
fn encode_query(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(pairs: &[(&str, &str)]) -> String {
        let data: Vec<Value> = pairs
            .iter()
            .map(|(code, train_no)| {
                serde_json::json!({ "station_train_code": code, "train_no": train_no })
            })
            .collect();
        serde_json::json!({ "data": data }).to_string()
    }

    #[test]
    fn merges_requests_by_prefix_and_returns_candidates() {
        let mut calls = Vec::new();
        let mut log = |_line: &str| {};
        let mut fetch = |url: &str| {
            let keyword = url.split("keyword=").nth(1).unwrap().to_string();
            calls.push(keyword.clone());
            Ok(match keyword.as_str() {
                "G1" => response(&[("G1", "24000000G10L"), ("G10", "5l00000G1010")]),
                "G2" => response(&[("G2", "24000000G20K")]),
                "G99" => response(&[]),
                _ => response(&[]),
            })
        };
        let mut sleep = |_ms: u64| {};
        let codes = ["G1", "G2", "G10", "G99"].map(str::to_string);
        let found =
            fetch_train_numbers_with(&codes, "2026-12-07", 4, &mut log, &mut fetch, &mut sleep);
        let mut entries: Vec<(String, String)> = found.into_iter().collect();
        entries.sort();
        assert_eq!(
            entries,
            vec![
                ("G1".to_string(), "24000000G10L".to_string()),
                ("G10".to_string(), "5l00000G1010".to_string()),
                ("G2".to_string(), "24000000G20K".to_string()),
            ]
        );
        calls.sort();
        assert_eq!(calls, vec!["G1", "G2", "G9", "G99"]);
    }

    #[test]
    fn budget_limits_requests_and_retries_empty_responses() {
        let mut calls = Vec::new();
        let mut log = |_line: &str| {};
        let mut fetch = |url: &str| {
            calls.push(url.split("keyword=").nth(1).unwrap().to_string());
            Ok(response(&[]))
        };
        let mut sleep = |_ms: u64| {};
        let codes = ["G1", "G2"].map(str::to_string);
        let found =
            fetch_train_numbers_with(&codes, "2026-12-07", 1, &mut log, &mut fetch, &mut sleep);
        assert!(found.is_empty());
        assert_eq!(calls, vec!["G1"]);
    }

    #[test]
    fn encodes_query_values_and_parses_search_objects() {
        assert_eq!(encode_query("G1"), "G1");
        assert_eq!(encode_query("a b"), "a%20b");
        let text = r#"{"data":[{"station_train_code":"G1","train_no":"24000000G10L"}]}"#;
        let objects = search_objects(text);
        assert_eq!(objects.len(), 1);
        assert_eq!(
            json_string(objects[0].get("train_no")),
            "24000000G10L".to_string()
        );
    }
}
