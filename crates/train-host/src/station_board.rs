//! 12306 车站大屏请求：网络访问留在 CLI 外壳，核心只接收候选车次。

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::thread;
use std::time::Duration;

use serde_json::Value;
use train_core::service_calendar::base_code;
use train_core::{
    DiscoveredTrain, StationBoardResult, normalize_station_name, parse_station_name_index,
};

use crate::data_source::UpstreamOrigins;
use crate::http_client;
use crate::upstream_signal::HttpResponse;

pub(crate) const STATION_PATH: &str = "/wxxcx/wechat/bigScreen/queryTrainByStation";
const REQUEST_TIMEOUT_MS: u64 = 12_000;
const REQUEST_ATTEMPTS: usize = 3;
const MAX_STATIONS: usize = 160;

/// 按站名查 12306 车站大屏，返回去重排序后的候选车次。
///
/// 站名电报码来自路路通 `runtime/station_name.js`；文件缺失时返回空结果。
pub fn fetch_station_board(
    origins: &UpstreamOrigins,
    runtime_dir: &Path,
    service_date: &str,
    station_names: &[String],
    log: &mut dyn FnMut(&str),
) -> Result<StationBoardResult, String> {
    let referer = origins.web_referer()?;
    let mut fetch = |url: &str, body: &str| {
        crate::pacing::wait_blocking(crate::pacing::Lane::StationBoard);
        request_text(url, body, &referer)
    };
    let mut sleep = |ms: u64| thread::sleep(Duration::from_millis(ms));
    fetch_station_board_with(
        origins,
        runtime_dir,
        service_date,
        station_names,
        log,
        &mut fetch,
        &mut sleep,
    )
}

/// 异步版车站大屏请求；重试、限速与解析规则与同步版一致。
pub async fn fetch_station_board_async(
    origins: &UpstreamOrigins,
    runtime_dir: &Path,
    service_date: &str,
    station_names: &[String],
    log: &(dyn Fn(&str) + Send + Sync),
) -> Result<StationBoardResult, String> {
    let url = origins.mobile_url(STATION_PATH)?;
    let referer = origins.web_referer()?;
    let mut builder = StationBoardBuilder::new(runtime_dir, service_date).await?;
    let mut log = |line: &str| log(line);
    while let Some((telecode, body)) = builder.next(station_names) {
        let response = post_with_retry_async(&url, &body, &referer).await;
        builder.ingest(&telecode, &response);
        builder.log_progress(&mut log);
    }
    Ok(builder.finish(station_names, &mut log))
}

fn fetch_station_board_with(
    origins: &UpstreamOrigins,
    runtime_dir: &Path,
    service_date: &str,
    station_names: &[String],
    log: &mut dyn FnMut(&str),
    fetch: &mut dyn FnMut(&str, &str) -> Result<HttpResponse, String>,
    sleep: &mut dyn FnMut(u64),
) -> Result<StationBoardResult, String> {
    let url = origins.mobile_url(STATION_PATH)?;
    let mut builder =
        StationBoardBuilder::from_telecodes(read_telecodes(runtime_dir), service_date);
    while let Some((telecode, body)) = builder.next(station_names) {
        let response = post_with_retry(&url, &body, fetch, sleep);
        builder.ingest(&telecode, &response);
        builder.log_progress(log);
    }
    Ok(builder.finish(station_names, log))
}

struct StationBoardBuilder {
    telecodes: HashMap<String, String>,
    day: String,
    next_name: usize,
    found: HashMap<String, DiscoveredTrain>,
    by_station: HashMap<String, HashSet<String>>,
    used: HashSet<String>,
    queried: usize,
}

impl StationBoardBuilder {
    async fn new(runtime_dir: &Path, service_date: &str) -> Result<Self, String> {
        let telecodes = read_telecodes_async(runtime_dir).await;
        Ok(Self::from_telecodes(telecodes, service_date))
    }

    fn from_telecodes(telecodes: HashMap<String, String>, service_date: &str) -> Self {
        Self {
            telecodes,
            day: service_date.trim().replace('-', ""),
            next_name: 0,
            found: HashMap::new(),
            by_station: HashMap::new(),
            used: HashSet::new(),
            queried: 0,
        }
    }

    fn next(&mut self, station_names: &[String]) -> Option<(String, String)> {
        while self.next_name < station_names.len() {
            if self.used.len() >= MAX_STATIONS {
                return None;
            }
            let name = &station_names[self.next_name];
            self.next_name += 1;
            let Some(telecode) = station_telecode(&self.telecodes, name) else {
                continue;
            };
            if !self.used.insert(telecode.clone()) {
                continue;
            }
            self.queried += 1;
            let body = format!(
                "train_start_date={}&train_station_code={telecode}",
                self.day
            );
            return Some((telecode.clone(), body));
        }
        None
    }

    fn ingest(&mut self, telecode: &str, response: &str) {
        let Some(data) = extract_data_array(response) else {
            return;
        };
        let station_codes = self.by_station.entry(telecode.to_string()).or_default();
        for object in data {
            let code = json_string(object.get("station_train_code"));
            let code = base_code(&code);
            if code.is_empty() {
                continue;
            }
            station_codes.insert(code.clone());
            let train = self
                .found
                .entry(code.clone())
                .or_insert_with(|| DiscoveredTrain {
                    code,
                    ..DiscoveredTrain::default()
                });
            if train.train_no.is_empty() {
                train.train_no = json_string(object.get("train_no"));
            }
            if train.from.is_empty() {
                train.from = clean_station(json_string(object.get("start_station_name")));
            }
            if train.to.is_empty() {
                train.to = clean_station(json_string(object.get("end_station_name")));
            }
        }
    }

    fn log_progress<F: FnMut(&str) + ?Sized>(&self, log: &mut F) {
        if self.queried.is_multiple_of(30) {
            log(&format!(
                "车站大屏已查 {} 站，发现 {} 趟车 ...",
                self.queried,
                self.found.len()
            ));
        }
    }

    fn finish<F: FnMut(&str) + ?Sized>(
        self,
        station_names: &[String],
        log: &mut F,
    ) -> StationBoardResult {
        let mut by_station_name = HashMap::new();
        for name in station_names {
            let codes = station_telecode(&self.telecodes, name)
                .and_then(|telecode| self.by_station.get(telecode))
                .cloned();
            if let Some(codes) = codes {
                by_station_name.insert(name.clone(), codes);
            }
        }
        let mut trains: Vec<DiscoveredTrain> = self.found.into_values().collect();
        trains.sort_by(|left, right| left.code.cmp(&right.code));
        if !trains.is_empty() {
            log(&format!(
                "12306 车站大屏共发现 {} 趟车（查询 {} 站）",
                trains.len(),
                self.queried
            ));
        }
        StationBoardResult {
            trains,
            queried: self.queried,
            by_station_name,
        }
    }
}

fn read_telecodes(runtime_dir: &Path) -> HashMap<String, String> {
    let path = runtime_dir.join("station_name.js");
    fs::read_to_string(path)
        .map(|text| parse_station_name_index(&text))
        .unwrap_or_default()
}

async fn read_telecodes_async(runtime_dir: &Path) -> HashMap<String, String> {
    let path = runtime_dir.join("station_name.js");
    tokio::fs::read_to_string(path)
        .await
        .map(|text| parse_station_name_index(&text))
        .unwrap_or_default()
}

fn station_telecode<'a>(telecodes: &'a HashMap<String, String>, name: &str) -> Option<&'a String> {
    let trimmed = name.trim();
    if let Some(code) = telecodes.get(trimmed) {
        return Some(code);
    }
    for suffix in ["火车站", "车站", "站"] {
        if trimmed.len() <= suffix.len() || !trimmed.ends_with(suffix) {
            continue;
        }
        let base = trimmed[..trimmed.len() - suffix.len()].trim();
        if let Some(code) = telecodes.get(base) {
            return Some(code);
        }
    }
    None
}

fn post_with_retry(
    url: &str,
    body: &str,
    fetch: &mut dyn FnMut(&str, &str) -> Result<HttpResponse, String>,
    sleep: &mut dyn FnMut(u64),
) -> String {
    for attempt in 0..REQUEST_ATTEMPTS {
        match retry_step(&fetch(url, body), attempt) {
            RetryStep::Return(text) => return text,
            RetryStep::Retry(delay_ms) => sleep(delay_ms),
        }
    }
    String::new()
}

async fn post_with_retry_async(url: &str, body: &str, referer: &str) -> String {
    for attempt in 0..REQUEST_ATTEMPTS {
        match retry_step(&request_text_async(url, body, referer).await, attempt) {
            RetryStep::Return(text) => return text,
            RetryStep::Retry(delay_ms) => tokio::time::sleep(Duration::from_millis(delay_ms)).await,
        }
    }
    String::new()
}

enum RetryStep {
    Return(String),
    Retry(u64),
}

fn retry_step(result: &Result<HttpResponse, String>, attempt: usize) -> RetryStep {
    match result {
        Ok(response) if response.body.contains("\"data\":") => {
            RetryStep::Return(response.body.clone())
        }
        Ok(response) if response.body.contains("M0003") && attempt + 1 < REQUEST_ATTEMPTS => {
            RetryStep::Retry(400)
        }
        Ok(response) => RetryStep::Return(response.body.clone()),
        Err(_) if attempt + 1 < REQUEST_ATTEMPTS => RetryStep::Retry(400 * (attempt as u64 + 1)),
        Err(_) => RetryStep::Return(String::new()),
    }
}

pub(crate) fn extract_data_array(text: &str) -> Option<Vec<Value>> {
    let marker = text.find("\"data\"")?;
    let colon = text[marker + 6..].find(':')? + marker + 6;
    let start = text[colon + 1..].find('[')? + colon + 1;
    let end = text[start + 1..].find(']')? + start + 1;
    let mut objects = Vec::new();
    for raw in json_objects(&text[start + 1..end]) {
        if let Ok(value) = serde_json::from_str::<Value>(&raw) {
            objects.push(value);
        }
    }
    Some(objects)
}

fn json_objects(text: &str) -> Vec<String> {
    let mut objects = Vec::new();
    let mut start = None;
    let mut depth = 0usize;
    let mut quoted = false;
    let mut escaped = false;
    for (index, ch) in text.char_indices() {
        if quoted {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                quoted = false;
            }
            continue;
        }
        match ch {
            '"' => quoted = true,
            '{' => {
                if depth == 0 {
                    start = Some(index);
                }
                depth += 1;
            }
            '}' if depth > 0 => {
                depth -= 1;
                if depth == 0
                    && let Some(start) = start.take()
                {
                    objects.push(text[start..=index].to_string());
                }
            }
            _ => {}
        }
    }
    objects
}

fn json_string(value: Option<&Value>) -> String {
    value
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string()
}

fn clean_station(raw: String) -> String {
    normalize_station_name(&raw)
}

fn request_text(url: &str, body: &str, referer: &str) -> Result<HttpResponse, String> {
    let response = http_client::shared()
        .post(url)
        .timeout(Duration::from_millis(REQUEST_TIMEOUT_MS))
        .header(
            "Content-Type",
            "application/x-www-form-urlencoded; charset=UTF-8",
        )
        .header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/122.0 Safari/537.36",
        )
        .header("Referer", referer)
        .header("Accept", "application/json, text/plain, */*")
        .body(body.to_string())
        .send()
        .map_err(|error| format!("请求失败：{error}"))?;
    let response = http_client::text_response(response)?;
    crate::pacing::observe(crate::pacing::Lane::StationBoard, response.signal());
    Ok(response)
}

async fn request_text_async(url: &str, body: &str, referer: &str) -> Result<HttpResponse, String> {
    crate::pacing::wait(crate::pacing::Lane::StationBoard).await;
    let response = http_client::shared_async()
        .post(url)
        .timeout(Duration::from_millis(REQUEST_TIMEOUT_MS))
        .header(
            "Content-Type",
            "application/x-www-form-urlencoded; charset=UTF-8",
        )
        .header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/122.0 Safari/537.36",
        )
        .header("Referer", referer)
        .header("Accept", "application/json, text/plain, */*")
        .body(body.to_string())
        .send()
        .await
        .map_err(|error| format!("请求失败：{error}"))?;
    let response = http_client::text_response_async(response).await?;
    crate::pacing::observe(crate::pacing::Lane::StationBoard, response.signal());
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn origins() -> UpstreamOrigins {
        UpstreamOrigins {
            mobile: Some("https://mobile.example.com".to_string()),
            web: Some("https://www.example.com".to_string()),
            ..UpstreamOrigins::default()
        }
    }

    fn runtime_with_stations() -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "yizhuan-station-board-{}-{}",
            std::process::id(),
            jiff::Timestamp::now().as_nanosecond()
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("station_name.js"),
            "var station_names = '@bjn|北京南|VNP|...@aoh|上海虹桥|AOH|...@shh|上海|SHH|...';",
        )
        .unwrap();
        (dir.clone(), dir)
    }

    fn response(rows: &[(&str, &str, &str, &str)]) -> String {
        let data: Vec<Value> = rows
            .iter()
            .map(|(code, train_no, from, to)| {
                serde_json::json!({
                    "station_train_code": code,
                    "train_no": train_no,
                    "start_station_name": from,
                    "end_station_name": to,
                })
            })
            .collect();
        serde_json::json!({ "data": data }).to_string()
    }

    fn fetched(body: String) -> HttpResponse {
        HttpResponse {
            status: 200,
            headers: Vec::new(),
            body,
        }
    }

    #[test]
    fn parses_station_board_and_deduplicates_by_base_code() {
        let (runtime, _) = runtime_with_stations();
        let mut fetch = |_url: &str, body: &str| {
            assert!(body.starts_with("train_start_date=20261201&train_station_code="));
            Ok(fetched(response(&[
                ("G1", "240000G1", "北京南", "上海虹桥"),
                ("G1", "240000G1", "北京南", "上海虹桥"),
                ("G3", "", "", "上海虹桥"),
            ])))
        };
        let mut sleep = |_ms: u64| {};
        let mut log = |_line: &str| {};
        let result = fetch_station_board_with(
            &origins(),
            &runtime,
            "2026-12-01",
            &[
                "北京南".to_string(),
                "上海虹桥".to_string(),
                "北京南".to_string(),
            ],
            &mut log,
            &mut fetch,
            &mut sleep,
        )
        .unwrap();
        assert_eq!(result.queried, 2);
        assert_eq!(result.trains.len(), 2);
        assert_eq!(result.trains[0].code, "G1");
        assert_eq!(result.trains[0].train_no, "240000G1");
        assert_eq!(result.trains[0].from, "北京南");
        assert_eq!(result.trains[1].code, "G3");
        assert_eq!(result.trains[1].to, "上海虹桥");
        assert_eq!(
            result.by_station_name["北京南"],
            ["G1".to_string(), "G3".to_string()].into_iter().collect()
        );
        fs::remove_dir_all(runtime).ok();
    }

    #[test]
    fn retries_m0003_and_recovers() {
        let (runtime, _) = runtime_with_stations();
        let mut attempts = 0;
        let mut fetch = |_url: &str, _body: &str| {
            attempts += 1;
            if attempts == 1 {
                Ok(fetched("{\"messages\":[{\"code\":\"M0003\"}]}".to_string()))
            } else {
                Ok(fetched(response(&[(
                    "G9",
                    "240000G9",
                    "北京南",
                    "上海虹桥",
                )])))
            }
        };
        let mut sleeps = Vec::new();
        let mut sleep = |ms: u64| sleeps.push(ms);
        let mut log = |_line: &str| {};
        let result = fetch_station_board_with(
            &origins(),
            &runtime,
            "2026-12-01",
            &["北京南".to_string()],
            &mut log,
            &mut fetch,
            &mut sleep,
        )
        .unwrap();
        assert_eq!(attempts, 2);
        assert_eq!(sleeps, vec![400]);
        assert_eq!(result.trains[0].code, "G9");
        fs::remove_dir_all(runtime).ok();
    }

    #[test]
    fn resolves_station_suffixes() {
        let (runtime, _) = runtime_with_stations();
        let mut fetch = |_url: &str, body: &str| {
            assert!(body.ends_with("train_station_code=VNP"));
            Ok(fetched(response(&[(
                "G1",
                "240000G1",
                "北京南",
                "上海虹桥",
            )])))
        };
        let mut sleep = |_ms: u64| {};
        let mut log = |_line: &str| {};
        let result = fetch_station_board_with(
            &origins(),
            &runtime,
            "2026-12-01",
            &["北京南站".to_string()],
            &mut log,
            &mut fetch,
            &mut sleep,
        )
        .unwrap();
        assert_eq!(result.queried, 1);
        assert_eq!(
            result.by_station_name["北京南站"],
            ["G1".to_string()].into_iter().collect()
        );
        fs::remove_dir_all(runtime).ok();
    }

    #[test]
    fn missing_runtime_returns_empty_without_requests() {
        let mut fetch =
            |_url: &str, _body: &str| -> Result<HttpResponse, String> { panic!("不应请求") };
        let mut sleep = |_ms: u64| {};
        let mut log = |_line: &str| {};
        let result = fetch_station_board_with(
            &origins(),
            Path::new("/definitely/missing"),
            "2026-12-01",
            &["北京南".to_string()],
            &mut log,
            &mut fetch,
            &mut sleep,
        )
        .unwrap();
        assert_eq!(result.queried, 0);
        assert!(result.trains.is_empty());
    }
}
