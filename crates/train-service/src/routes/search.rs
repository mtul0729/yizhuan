//! `POST /api/search`：按乘车日装载窗口、按需同步快照并补全车次。

use axum::body::Body;
use axum::response::Response;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashSet};
use train_core::{
    DESKTOP_PROFILE, MAX_CANDIDATE_NAMES, MOBILE_PROFILE, SearchExtras, SearchMode, SearchOptions,
    SearchOutcome, SearchRequest, is_iso_date, resolve_station, search_product, search_product_set,
};
use train_host::search_run::{
    AsyncSearchRunRequest, AsyncSnapshotSyncConfig, SearchPorts, StationPolicy,
};

use super::{Ctx, api_error, error_response};
use crate::http::{self, HttpError, SEARCH_LIMIT};
use crate::search_ports::SearchSettings;
use crate::snapshot_runner::AsyncSnapshotSyncRunner;

#[derive(Clone)]
pub(crate) struct SearchPayload {
    pub(crate) from: String,
    pub(crate) to: String,
    pub(crate) options: Value,
    pub(crate) mode: SearchMode,
    pub(crate) slack: i32,
    pub(crate) travel_date: String,
    pub(crate) mobile: bool,
    pub(crate) origin_candidates: Option<Vec<String>>,
    pub(crate) destination_candidates: Option<Vec<String>>,
}

struct PreparedSearch {
    options: SearchOptions,
    city_index: BTreeMap<String, Vec<String>>,
}

#[derive(Debug)]
struct CandidateInputError(String);

impl std::fmt::Display for CandidateInputError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for CandidateInputError {}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchResponse {
    #[serde(flatten)]
    outcome: SearchOutcome,
    discovery_notice: String,
}

pub(crate) async fn handle(ctx: &Ctx<'_>, body: Body) -> Response {
    if !http::same_origin(ctx.headers) {
        return api_error(HttpError::forbidden("只接受同源请求"));
    }
    let bytes = match read_body(body).await {
        Ok(bytes) => bytes,
        Err(error) => return api_error(error),
    };
    let value = match http::parse_json(&bytes, SEARCH_LIMIT) {
        Ok(value) => value,
        Err(error) => return api_error(error),
    };
    let payload = match parse_payload(&value) {
        Ok(payload) => payload,
        Err(error) => return api_error(error),
    };
    let snapshot = ctx.state.snapshot_sync.clone();
    let failures = ctx.state.sync_failures.clone();
    let ports = ctx.state.search_ports.clone();
    let settings = ctx.state.search_settings.clone();
    let runtime = SearchRuntime {
        online_enabled: ctx.state.online_active(),
        data_dir: ctx.state.options.data_dir.clone(),
        cache_dir: ctx.state.options.cache_dir.clone(),
    };
    let result = run_search(payload, snapshot, failures, ports, &settings, runtime).await;
    match result {
        Ok(response) => http::ok(&response),
        Err(error) => match error.downcast_ref::<CandidateInputError>() {
            Some(candidate) => api_error(HttpError::bad_request(candidate.0.clone())),
            None => error_response(error, "search"),
        },
    }
}

struct SearchRuntime {
    online_enabled: bool,
    data_dir: std::path::PathBuf,
    cache_dir: std::path::PathBuf,
}

async fn run_search(
    payload: SearchPayload,
    snapshot: std::sync::Arc<dyn AsyncSnapshotSyncRunner>,
    failures: std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, i64>>>,
    ports: std::sync::Arc<dyn SearchPorts>,
    settings: &SearchSettings,
    runtime: SearchRuntime,
) -> anyhow::Result<SearchResponse> {
    let SearchRuntime {
        online_enabled,
        data_dir,
        cache_dir,
    } = runtime;
    let max_arrival_days = SearchRequest::from_json(&payload.options)?.max_arrival_days;
    let service_date = (!payload.travel_date.is_empty()).then(|| payload.travel_date.clone());
    let profile = if payload.mobile {
        MOBILE_PROFILE
    } else {
        DESKTOP_PROFILE
    };
    let extras = SearchExtras {
        mode: payload.mode,
        slack: payload.slack,
        travel_date: payload.travel_date.clone(),
        can_network: online_enabled,
        verify_online: online_enabled,
    };
    let payload = std::sync::Arc::new(payload);
    let prepare_payload = std::sync::Arc::clone(&payload);
    let prepare_cache_dir = cache_dir.clone();
    let search_payload = std::sync::Arc::clone(&payload);
    let run = train_host::search_run::run_async(
        AsyncSearchRunRequest {
            data_dir,
            db: None,
            service_date,
            max_arrival_days,
            from: payload.from.clone(),
            to: payload.to.clone(),
            station_policy: StationPolicy::Optional,
            discovery_budget: settings.discovery_budget,
            ports: Some(ports),
            sync: Some(AsyncSnapshotSyncConfig {
                runner: snapshot,
                failures,
                retry_ms: settings.sync_retry_ms,
                budget: settings.snapshot_budget,
            }),
            bridge: std::sync::Arc::new(crate::blocking::ServiceBlockingBridge),
        },
        move |loaded, _context| {
            let request = SearchRequest::from_json(&prepare_payload.options)?;
            let mut options = request.resolve(&loaded.timetable)?;
            options.bed_rules = Some(loaded.seat_rules.clone());
            let known: HashSet<String> = loaded
                .timetable
                .stations
                .iter()
                .map(|station| station.name.clone())
                .collect();
            let city_index = train_host::data::filter_city_index(
                train_host::data::load_city_index(&prepare_cache_dir),
                &known,
            );
            for (names, side) in [
                (&prepare_payload.origin_candidates, "出发"),
                (&prepare_payload.destination_candidates, "目的"),
            ] {
                if let Some(names) = names {
                    validate_candidates(&loaded.timetable, &city_index, names, side)
                        .map_err(|message| anyhow::Error::new(CandidateInputError(message)))?;
                }
            }
            Ok(PreparedSearch {
                options,
                city_index,
            })
        },
        move |data, prepared, context| {
            let PreparedSearch {
                options,
                city_index,
            } = prepared;
            let mut options = options.clone();
            let origin = effective_candidates(
                &search_payload.from,
                &search_payload.origin_candidates,
                city_index,
            );
            let destination = effective_candidates(
                &search_payload.to,
                &search_payload.destination_candidates,
                city_index,
            );
            if origin_uses_city_semantics(
                &search_payload.from,
                &search_payload.origin_candidates,
                city_index,
            ) {
                options.include_same_city_at_start = false;
            }
            let verifier = context
                .verifier
                .as_mut()
                .map(|value| &mut **value as &mut dyn train_core::StoppedVerifier);
            match (origin, destination) {
                (None, None) => Ok(search_product(
                    data,
                    &search_payload.from,
                    &search_payload.to,
                    &options,
                    profile,
                    &extras,
                    verifier,
                )),
                (origin, destination) => {
                    let origin = origin.unwrap_or_else(|| vec![search_payload.from.clone()]);
                    let destination =
                        destination.unwrap_or_else(|| vec![search_payload.to.clone()]);
                    Ok(search_product_set(
                        data,
                        &origin,
                        &destination,
                        city_index,
                        &options,
                        profile,
                        &extras,
                        verifier,
                    ))
                }
            }
        },
    )
    .await?;
    Ok(SearchResponse {
        outcome: run.outcome,
        discovery_notice: run.discovery_notice,
    })
}

/// 城市名端点直接展开为城市车站集合；显式候选原样保留。
fn effective_candidates(
    name: &str,
    explicit: &Option<Vec<String>>,
    city_index: &BTreeMap<String, Vec<String>>,
) -> Option<Vec<String>> {
    explicit.clone().or_else(|| {
        let name = name.trim();
        city_index
            .contains_key(name)
            .then(|| vec![name.to_string()])
    })
}

/// 城市名出发表示“城市任一车站直接上车”，不再补出发端同城接驳。
fn origin_uses_city_semantics(
    name: &str,
    explicit: &Option<Vec<String>>,
    city_index: &BTreeMap<String, Vec<String>>,
) -> bool {
    match explicit {
        Some(names) => names
            .iter()
            .any(|name| city_index.contains_key(name.trim())),
        None => city_index.contains_key(name.trim()),
    }
}

async fn read_body(body: Body) -> Result<axum::body::Bytes, HttpError> {
    match axum::body::to_bytes(body, SEARCH_LIMIT + 1).await {
        Ok(bytes) if bytes.len() > SEARCH_LIMIT => Err(HttpError::too_large("请求体过大")),
        Ok(bytes) => Ok(bytes),
        Err(_) => Err(HttpError::too_large("请求体过大")),
    }
}

pub(crate) fn parse_payload(value: &Value) -> Result<SearchPayload, HttpError> {
    let row: Option<&Map<String, Value>> = match value {
        Value::Object(object) => Some(object),
        Value::Array(_) => None,
        _ => return Err(HttpError::bad_request("搜索参数需要对象")),
    };
    let from = row
        .and_then(|row| row.get("from"))
        .map(js_string)
        .unwrap_or_default()
        .trim()
        .to_string();
    let to = row
        .and_then(|row| row.get("to"))
        .map(js_string)
        .unwrap_or_default()
        .trim()
        .to_string();
    if from.is_empty() || to.is_empty() {
        return Err(HttpError::bad_request("出发站与目的站不能为空"));
    }
    let mode_text = row
        .and_then(|row| row.get("mode"))
        .map(js_string)
        .unwrap_or_default();
    let mode_text = if mode_text.is_empty() {
        "normal".to_string()
    } else {
        mode_text
    };
    let mode = match mode_text.as_str() {
        "normal" => SearchMode::Normal,
        "multi" => SearchMode::Multi,
        "split" => SearchMode::Split,
        _ => return Err(HttpError::bad_request("mode 不合法")),
    };
    let travel_date = row
        .and_then(|row| row.get("travelDate"))
        .map(js_string)
        .unwrap_or_default()
        .trim()
        .to_string();
    if !travel_date.is_empty() && !is_iso_date(&travel_date) {
        return Err(HttpError::bad_request("travelDate 需要 YYYY-MM-DD"));
    }
    let slack = row
        .and_then(|row| row.get("slack"))
        .map(js_number)
        .unwrap_or(0.0);
    let slack = if slack.is_finite() {
        slack.clamp(0.0, 1440.0) as i32
    } else {
        0
    };
    let options = row
        .and_then(|row| row.get("options"))
        .filter(|value| value.is_object())
        .cloned()
        .unwrap_or_else(|| json!({}));
    let mobile = row
        .and_then(|row| row.get("profile"))
        .map(js_string)
        .is_some_and(|profile| profile == "mobile");
    Ok(SearchPayload {
        from,
        to,
        options,
        mode,
        slack,
        travel_date,
        mobile,
        origin_candidates: candidate_names(row, "originCandidates")?,
        destination_candidates: candidate_names(row, "destinationCandidates")?,
    })
}

fn candidate_names(
    row: Option<&Map<String, Value>>,
    key: &str,
) -> Result<Option<Vec<String>>, HttpError> {
    let Some(value) = row.and_then(|row| row.get(key)) else {
        return Ok(None);
    };
    let Value::Array(items) = value else {
        return Err(HttpError::bad_request(format!("{key} 需要字符串数组")));
    };
    if items.is_empty() {
        return Err(HttpError::bad_request(format!("{key} 不能为空")));
    }
    if items.len() > MAX_CANDIDATE_NAMES {
        return Err(HttpError::bad_request(format!(
            "{key} 最多 {MAX_CANDIDATE_NAMES} 个名称"
        )));
    }
    let mut names = Vec::new();
    let mut seen = HashSet::new();
    for item in items {
        let Value::String(text) = item else {
            return Err(HttpError::bad_request(format!("{key} 需要字符串数组")));
        };
        let text = text.trim();
        if text.is_empty() {
            return Err(HttpError::bad_request(format!("{key} 存在空名称")));
        }
        if !seen.insert(text.to_string()) {
            return Err(HttpError::bad_request(format!("{key} 中“{text}”重复")));
        }
        names.push(text.to_string());
    }
    Ok(Some(names))
}

fn validate_candidates(
    data: &train_core::Timetable,
    city_index: &BTreeMap<String, Vec<String>>,
    names: &[String],
    side: &str,
) -> Result<(), String> {
    for name in names {
        let city_known = city_index.get(name).is_some_and(|stations| {
            stations
                .iter()
                .any(|station| resolve_station(data, station).is_some())
        });
        if !city_known && resolve_station(data, name).is_none() {
            return Err(format!("没有找到{side}候选“{name}”。"));
        }
    }
    Ok(())
}

fn js_string(value: &Value) -> String {
    if !js_truthy(value) {
        return String::new();
    }
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(value) => value.to_string(),
        Value::Array(items) => items
            .iter()
            .map(|item| {
                if matches!(item, Value::Null) {
                    String::new()
                } else {
                    js_string(item)
                }
            })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".to_string(),
        Value::Null => String::new(),
    }
}

fn js_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(number) => number.as_f64().is_some_and(|value| value != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

pub(crate) fn js_number(value: &Value) -> f64 {
    if !js_truthy(value) {
        return 0.0;
    }
    match value {
        Value::Number(number) => number.as_f64().unwrap_or(f64::NAN),
        Value::String(text) => text.trim().parse::<f64>().unwrap_or(f64::NAN),
        Value::Bool(true) => 1.0,
        Value::Bool(false) => 0.0,
        Value::Array(items) if items.len() == 1 => js_number(&items[0]),
        _ => f64::NAN,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn city_index() -> BTreeMap<String, Vec<String>> {
        BTreeMap::from([
            (
                "北京".to_string(),
                vec!["北京".to_string(), "北京南".to_string()],
            ),
            ("上海".to_string(), vec!["上海虹桥".to_string()]),
        ])
    }

    #[test]
    fn city_name_without_candidates_expands_to_city_set() {
        let index = city_index();
        assert_eq!(
            effective_candidates("北京", &None, &index),
            Some(vec!["北京".to_string()])
        );
        assert!(origin_uses_city_semantics("北京", &None, &index));
    }

    #[test]
    fn explicit_station_candidates_keep_station_semantics() {
        let index = city_index();
        let explicit = Some(vec!["北京南".to_string(), "天津南".to_string()]);
        assert_eq!(effective_candidates("北京南", &explicit, &index), explicit);
        assert!(!origin_uses_city_semantics("北京南", &explicit, &index));
    }

    #[test]
    fn explicit_city_candidate_uses_city_semantics() {
        let index = city_index();
        let explicit = Some(vec!["北京".to_string(), "天津".to_string()]);
        assert!(origin_uses_city_semantics("北京南", &explicit, &index));
    }
}
