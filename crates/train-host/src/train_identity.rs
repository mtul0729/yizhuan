//! 12306 车次身份请求：网络访问留在 CLI 外壳，核心只接收 `车次 → train_no`。

use std::collections::{HashMap, HashSet};
use std::thread;
use std::time::Duration;

use serde_json::Value;
use train_core::service_calendar::base_code;

use crate::data_source::UpstreamOrigins;
use crate::http_client;
use crate::upstream_signal::HttpResponse;
use crate::urlencode::component as encode_query;

pub(crate) const SEARCH_PATH: &str = "/search/v1/train/search";
const REQUEST_TIMEOUT_MS: u64 = 12_000;
const REQUEST_ATTEMPTS: usize = 3;
const PREFIX_LENGTHS: [usize; 3] = [2, 3, 4];

/// 一次身份补全的结果，`queries` 是实际发出的前缀请求数。
#[derive(Debug, Default)]
pub struct TrainNumberFetch {
    pub found: HashMap<String, String>,
    pub queries: usize,
}

/// 按车次前缀从 12306 搜索接口补 `train_no`，只补给定车次。
pub fn fetch_train_numbers(
    origins: &UpstreamOrigins,
    codes: &[String],
    travel_date: &str,
    budget: usize,
    log: &mut dyn FnMut(&str),
) -> HashMap<String, String> {
    fetch_train_numbers_with_usage(origins, codes, travel_date, budget, log).found
}

/// 与 `fetch_train_numbers` 相同，但同时返回消耗的请求预算。
pub fn fetch_train_numbers_with_usage(
    origins: &UpstreamOrigins,
    codes: &[String],
    travel_date: &str,
    budget: usize,
    log: &mut dyn FnMut(&str),
) -> TrainNumberFetch {
    let Ok(base_url) = origins.search_url(SEARCH_PATH) else {
        log("未配置 12306 搜索入口 `search`，跳过车次身份补全");
        return TrainNumberFetch::default();
    };
    let mut fetch = |url: &str| {
        crate::pacing::wait_blocking(crate::pacing::Lane::TrainIdentity);
        request_text(url)
    };
    let mut sleep = |ms: u64| thread::sleep(Duration::from_millis(ms));
    fetch_train_numbers_with_usage_with(
        codes,
        travel_date,
        budget,
        base_url,
        log,
        &mut fetch,
        &mut sleep,
    )
}

/// 异步版本；前缀合并、预算与限速顺序与同步实现完全一致。
pub async fn fetch_train_numbers_with_usage_async(
    origins: &UpstreamOrigins,
    codes: &[String],
    travel_date: &str,
    budget: usize,
    log: &mut (dyn FnMut(&str) + Send),
) -> TrainNumberFetch {
    let Ok(base_url) = origins.search_url(SEARCH_PATH) else {
        log("未配置 12306 搜索入口 `search`，跳过车次身份补全");
        return TrainNumberFetch::default();
    };
    let mut query = TrainNumberQuery::new(codes, travel_date, budget, base_url);
    while let Some(url) = query.next_url() {
        let json = get_text_with_retry_async(&url, log).await;
        if !json.is_empty() {
            query.record(&json);
        }
        if query.queried.is_multiple_of(20) {
            log(&format!(
                "12306 车次身份：已查 {} 个前缀，补到 {} 趟",
                query.queried,
                query.found.len()
            ));
        }
    }
    query.finish()
}

#[cfg(test)]
fn fetch_train_numbers_with(
    origins: &UpstreamOrigins,
    codes: &[String],
    travel_date: &str,
    budget: usize,
    log: &mut dyn FnMut(&str),
    fetch: &mut dyn FnMut(&str) -> Result<HttpResponse, String>,
    sleep: &mut dyn FnMut(u64),
) -> HashMap<String, String> {
    let Ok(base_url) = origins.search_url(SEARCH_PATH) else {
        log("未配置 12306 搜索入口 `search`，跳过车次身份补全");
        return HashMap::new();
    };
    fetch_train_numbers_with_usage_with(codes, travel_date, budget, base_url, log, fetch, sleep)
        .found
}

fn fetch_train_numbers_with_usage_with(
    codes: &[String],
    travel_date: &str,
    budget: usize,
    base_url: String,
    log: &mut dyn FnMut(&str),
    fetch: &mut dyn FnMut(&str) -> Result<HttpResponse, String>,
    sleep: &mut dyn FnMut(u64),
) -> TrainNumberFetch {
    let mut query = TrainNumberQuery::new(codes, travel_date, budget, base_url);
    while let Some(url) = query.next_url() {
        let json = get_text_with_retry(&url, log, fetch, sleep);
        if !json.is_empty() {
            query.record(&json);
        }
        if query.queried.is_multiple_of(20) {
            log(&format!(
                "12306 车次身份：已查 {} 个前缀，补到 {} 趟",
                query.queried,
                query.found.len()
            ));
        }
    }
    query.finish()
}

struct TrainNumberQuery {
    wanted: HashSet<String>,
    day: String,
    budget: usize,
    queried: usize,
    queried_prefixes: HashSet<String>,
    found: HashMap<String, String>,
    base_url: String,
    level: usize,
    pending: Vec<(String, usize)>,
}

impl TrainNumberQuery {
    fn new(codes: &[String], travel_date: &str, budget: usize, base_url: String) -> Self {
        let wanted: HashSet<String> = codes
            .iter()
            .filter_map(|raw| {
                let code = base_code(raw);
                (!code.is_empty()).then_some(code)
            })
            .collect();
        Self {
            wanted,
            day: travel_date.trim().replace('-', ""),
            budget,
            queried: 0,
            queried_prefixes: HashSet::new(),
            found: HashMap::new(),
            base_url,
            level: 0,
            pending: Vec::new(),
        }
    }

    /// 返回下一个待请求的前缀 URL；预算耗尽或没有未覆盖车次时返回 `None`。
    fn next_url(&mut self) -> Option<String> {
        loop {
            if self.budget == 0 || self.wanted.is_empty() {
                return None;
            }
            if self.pending.is_empty() {
                let length = *PREFIX_LENGTHS.get(self.level)?;
                self.level += 1;
                let mut groups: HashMap<String, Vec<String>> = HashMap::new();
                for code in &self.wanted {
                    if self.found.contains_key(code) {
                        continue;
                    }
                    let prefix: String = code
                        .chars()
                        .take(length.min(code.chars().count()))
                        .collect();
                    if self.queried_prefixes.contains(&prefix) {
                        continue;
                    }
                    groups.entry(prefix).or_default().push(code.clone());
                }
                if groups.is_empty() {
                    continue;
                }
                self.pending = groups
                    .into_iter()
                    .map(|(prefix, codes)| (prefix, codes.len()))
                    .collect();
                self.pending
                    .sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));
            }
            let (prefix, _) = self.pending.remove(0);
            if !self.queried_prefixes.insert(prefix.clone()) {
                continue;
            }
            self.budget -= 1;
            self.queried += 1;
            return Some(format!(
                "{}?date={}&keyword={}",
                self.base_url,
                self.day,
                encode_query(&prefix)
            ));
        }
    }

    fn record(&mut self, text: &str) {
        for object in search_objects(text) {
            let code = base_code(&json_string(object.get("station_train_code")));
            let train_no = json_string(object.get("train_no"));
            if !code.is_empty() && !train_no.is_empty() && self.wanted.contains(&code) {
                self.found.insert(code, train_no);
            }
        }
    }

    fn finish(self) -> TrainNumberFetch {
        TrainNumberFetch {
            found: self.found,
            queries: self.queried,
        }
    }
}

fn get_text_with_retry(
    url: &str,
    log: &mut dyn FnMut(&str),
    fetch: &mut dyn FnMut(&str) -> Result<HttpResponse, String>,
    sleep: &mut dyn FnMut(u64),
) -> String {
    let mut last_error = String::new();
    for attempt in 0..REQUEST_ATTEMPTS {
        match fetch(url) {
            Ok(response) if !response.body.is_empty() => return response.body,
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

async fn get_text_with_retry_async(url: &str, log: &mut (dyn FnMut(&str) + Send)) -> String {
    let mut last_error = String::new();
    for attempt in 0..REQUEST_ATTEMPTS {
        match request_text_async(url).await {
            Ok(response) if !response.body.is_empty() => return response.body,
            Ok(_) => last_error.clear(),
            Err(error) => last_error = error,
        }
        if attempt + 1 == REQUEST_ATTEMPTS {
            if !last_error.is_empty() {
                log(&format!("12306 请求失败（{url}）：{last_error}"));
            }
        } else {
            tokio::time::sleep(Duration::from_millis(500 * (attempt as u64 + 1))).await;
        }
    }
    String::new()
}

fn request_text(url: &str) -> Result<HttpResponse, String> {
    let response = http_client::shared()
        .get(url)
        .timeout(Duration::from_millis(REQUEST_TIMEOUT_MS))
        .send()
        .map_err(|error| format!("请求失败：{error}"))?;
    let response = http_client::text_response(response)?;
    crate::pacing::observe(crate::pacing::Lane::TrainIdentity, response.signal());
    Ok(response)
}

async fn request_text_async(url: &str) -> Result<HttpResponse, String> {
    crate::pacing::wait(crate::pacing::Lane::TrainIdentity).await;
    let response = http_client::shared_async()
        .get(url)
        .timeout(Duration::from_millis(REQUEST_TIMEOUT_MS))
        .send()
        .await
        .map_err(|error| format!("请求失败：{error}"))?;
    let response = http_client::text_response_async(response).await?;
    crate::pacing::observe(crate::pacing::Lane::TrainIdentity, response.signal());
    Ok(response)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn origins() -> UpstreamOrigins {
        UpstreamOrigins {
            search: Some("https://search.example.com".to_string()),
            ..UpstreamOrigins::default()
        }
    }

    fn response(pairs: &[(&str, &str)]) -> String {
        let data: Vec<Value> = pairs
            .iter()
            .map(|(code, train_no)| {
                serde_json::json!({ "station_train_code": code, "train_no": train_no })
            })
            .collect();
        serde_json::json!({ "data": data }).to_string()
    }

    fn ok(body: String) -> HttpResponse {
        HttpResponse {
            status: 200,
            headers: Vec::new(),
            body,
        }
    }

    #[test]
    fn merges_requests_by_prefix_and_returns_candidates() {
        let mut calls = Vec::new();
        let mut log = |_line: &str| {};
        let mut fetch = |url: &str| {
            let keyword = url.split("keyword=").nth(1).unwrap().to_string();
            calls.push(keyword.clone());
            Ok(ok(match keyword.as_str() {
                "G1" => response(&[("G1", "24000000G10L"), ("G10", "5l00000G1010")]),
                "G2" => response(&[("G2", "24000000G20K")]),
                "G99" => response(&[]),
                _ => response(&[]),
            }))
        };
        let mut sleep = |_ms: u64| {};
        let codes = ["G1", "G2", "G10", "G99"].map(str::to_string);
        let found = fetch_train_numbers_with(
            &origins(),
            &codes,
            "2026-12-07",
            4,
            &mut log,
            &mut fetch,
            &mut sleep,
        );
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
            Ok(ok(response(&[])))
        };
        let mut sleep = |_ms: u64| {};
        let codes = ["G1", "G2"].map(str::to_string);
        let found = fetch_train_numbers_with(
            &origins(),
            &codes,
            "2026-12-07",
            1,
            &mut log,
            &mut fetch,
            &mut sleep,
        );
        assert!(found.is_empty());
        assert_eq!(calls, vec!["G1"]);
    }

    #[test]
    fn query_planner_keeps_prefix_order_and_budget() {
        let codes = ["G1", "G2", "G10", "G99"].map(str::to_string);
        let mut query = TrainNumberQuery::new(
            &codes,
            "2026-12-07",
            4,
            "https://search.example.com/search/v1/train/search".to_string(),
        );
        let mut keywords = Vec::new();
        while let Some(url) = query.next_url() {
            let keyword = url.split("keyword=").nth(1).unwrap().to_string();
            let text = match keyword.as_str() {
                "G1" => response(&[("G1", "24000000G10L"), ("G10", "5l00000G1010")]),
                "G2" => response(&[("G2", "24000000G20K")]),
                _ => response(&[]),
            };
            query.record(&text);
            keywords.push(keyword);
        }
        assert_eq!(keywords, vec!["G1", "G2", "G9", "G99"]);
        assert_eq!(query.queried, 4);
        assert_eq!(query.budget, 0);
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
