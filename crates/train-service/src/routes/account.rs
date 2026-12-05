//! 账号路由：本机校验、扫码登录、会话状态与本人行程。

use std::collections::{HashMap, HashSet};

use axum::body::Body;
use axum::http::{Method, StatusCode, header::CONTENT_LENGTH};
use axum::response::Response;
use serde::Serialize;
use serde_json::{Value, json};
use train_core::{
    ACCOUNT_TRIP_DISCLAIMER, ACCOUNT_TRIP_MAX_ONLINE_CHECKS, ACCOUNT_TRIP_MIN_TRANSFER_MINUTES,
    AccountTripCheck, AccountTripReminder, AccountTripSegment, OnlineQuery, build_trip_reminders,
    trip_check_key,
};
use train_host::account::AccountError;

use super::Ctx;
use crate::account_runner::AccountRunner;
use crate::http::{self, ACCOUNT_POLL_LIMIT};
use crate::online_runner::OnlineRunner;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct AccountTripCoverage {
    online: bool,
    trips: usize,
    unique_checks: usize,
    checked: usize,
    failed: usize,
    skipped: usize,
    max_online_checks: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TripsResponse {
    disclaimer: &'static str,
    checked_at: String,
    state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
    trips: Vec<AccountTripSegment>,
    reminders: Vec<AccountTripReminder>,
    warnings: Vec<String>,
    min_transfer_minutes: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    coverage: Option<AccountTripCoverage>,
}

struct TripRiskResult {
    trips: Vec<AccountTripSegment>,
    reminders: Vec<AccountTripReminder>,
    warnings: Vec<String>,
    coverage: AccountTripCoverage,
}

pub(crate) async fn status(ctx: &Ctx<'_>, method: &Method) -> Response {
    if let Some(response) = local_guard(ctx, false) {
        return response;
    }
    if let Some(response) = require_method(method, Method::GET) {
        return response;
    }
    http::ok(&ctx.state.account.status())
}

pub(crate) async fn trips(ctx: &Ctx<'_>, method: &Method) -> Response {
    if let Some(response) = local_guard(ctx, true) {
        return response;
    }
    if let Some(response) = require_method(method, Method::GET) {
        return response;
    }
    if !ctx.state.account.status().logged_in {
        return http::ok(&baseline(Some("尚未登录 12306".to_string())));
    }

    let account = ctx.state.account.clone();
    let online = ctx.state.online.clone();
    let result =
        tokio::task::spawn_blocking(move || analyze_trips(account.as_ref(), online.as_ref())).await;
    match result {
        Ok(Ok(risk)) => {
            let message = if risk.trips.is_empty() {
                Some("没有查到未出行行程".to_string())
            } else {
                None
            };
            http::ok(&TripsResponse {
                disclaimer: ACCOUNT_TRIP_DISCLAIMER,
                checked_at: now_iso(),
                state: "ok",
                message,
                trips: risk.trips,
                reminders: risk.reminders,
                warnings: risk.warnings,
                min_transfer_minutes: ACCOUNT_TRIP_MIN_TRANSFER_MINUTES,
                coverage: Some(risk.coverage),
            })
        }
        Ok(Err(AccountError::LoginRequired(message))) => http::ok(&baseline(Some(message))),
        Ok(Err(AccountError::Failed(message))) => {
            eprintln!("train-transfer account trips: {message}");
            http::ok(&error_baseline())
        }
        Err(error) => {
            eprintln!("train-transfer account trips: {error}");
            http::ok(&error_baseline())
        }
    }
}

pub(crate) async fn qr(ctx: &Ctx<'_>, method: &Method) -> Response {
    if let Some(response) = local_guard(ctx, false) {
        return response;
    }
    if let Some(response) = require_method(method, Method::POST) {
        return response;
    }
    if !http::same_origin(ctx.headers) {
        return http::json(StatusCode::FORBIDDEN, &json!({ "error": "只接受同源请求" }));
    }
    let runner = ctx.state.account.clone();
    match tokio::task::spawn_blocking(move || runner.start_qr()).await {
        Ok(Ok(payload)) => http::ok(&payload),
        Ok(Err(message)) => {
            eprintln!("train-transfer account qr: {message}");
            http::json(
                StatusCode::BAD_GATEWAY,
                &json!({ "error": "12306 登录暂时不可用" }),
            )
        }
        Err(error) => {
            eprintln!("train-transfer account qr: {error}");
            http::json(
                StatusCode::BAD_GATEWAY,
                &json!({ "error": "12306 登录暂时不可用" }),
            )
        }
    }
}

pub(crate) async fn poll(ctx: &Ctx<'_>, method: &Method, body: Body) -> Response {
    if let Some(response) = local_guard(ctx, false) {
        return response;
    }
    if let Some(response) = require_method(method, Method::POST) {
        return response;
    }
    if !http::same_origin(ctx.headers) {
        return http::json(StatusCode::FORBIDDEN, &json!({ "error": "只接受同源请求" }));
    }
    let invalid_body = || {
        http::json(
            StatusCode::BAD_REQUEST,
            &json!({ "error": "请求体需要 JSON" }),
        )
    };
    if let Some(declared) = ctx
        .headers
        .get(CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<usize>().ok())
        && declared > ACCOUNT_POLL_LIMIT
    {
        return invalid_body();
    }
    // TS 先按 content-length 字节预检，再按 text.length（UTF-16 码元）判断。
    let bytes = match axum::body::to_bytes(body, ACCOUNT_POLL_LIMIT * 3 + 1).await {
        Ok(bytes)
            if String::from_utf8_lossy(&bytes).encode_utf16().count() <= ACCOUNT_POLL_LIMIT =>
        {
            bytes
        }
        _ => return invalid_body(),
    };
    let value: Value = match serde_json::from_slice(&bytes) {
        Ok(value) => value,
        Err(_) => return invalid_body(),
    };
    let id = poll_id(value.get("id"));
    if id.is_empty() || id.encode_utf16().count() > 80 {
        return http::json(StatusCode::BAD_REQUEST, &json!({ "error": "id 不合法" }));
    }
    let runner = ctx.state.account.clone();
    match tokio::task::spawn_blocking(move || runner.poll_qr(&id)).await {
        Ok(Ok(payload)) => http::ok(&payload),
        Ok(Err(message)) => {
            eprintln!("train-transfer account poll: {message}");
            http::json(
                StatusCode::BAD_GATEWAY,
                &json!({ "error": "12306 扫码状态暂时不可用" }),
            )
        }
        Err(error) => {
            eprintln!("train-transfer account poll: {error}");
            http::json(
                StatusCode::BAD_GATEWAY,
                &json!({ "error": "12306 扫码状态暂时不可用" }),
            )
        }
    }
}

/// 对齐 TS `String(body?.id || '')`：JSON 假值变成空串，其余按 JS 字符串规则。
fn poll_id(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) | Some(Value::Bool(false)) => String::new(),
        Some(Value::Number(number)) if number.as_f64() == Some(0.0) => String::new(),
        Some(Value::String(text)) if text.is_empty() => String::new(),
        Some(value) => js_to_string(value),
    }
}

fn js_to_string(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(value) => value.to_string(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.clone(),
        Value::Array(items) => items
            .iter()
            .map(|item| match item {
                Value::Null => String::new(),
                item => js_to_string(item),
            })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".to_string(),
    }
}

pub(crate) async fn logout(ctx: &Ctx<'_>, method: &Method) -> Response {
    if let Some(response) = local_guard(ctx, false) {
        return response;
    }
    if let Some(response) = require_method(method, Method::POST) {
        return response;
    }
    if !http::same_origin(ctx.headers) {
        return http::json(StatusCode::FORBIDDEN, &json!({ "error": "只接受同源请求" }));
    }
    ctx.state.account.logout();
    http::ok(&ctx.state.account.status())
}

fn local_guard(ctx: &Ctx<'_>, with_disclaimer: bool) -> Option<Response> {
    if http::local_request(ctx.peer) {
        return None;
    }
    let body = if with_disclaimer {
        json!({
            "error": "账号接口仅允许本机访问",
            "disclaimer": ACCOUNT_TRIP_DISCLAIMER,
        })
    } else {
        json!({ "error": "账号接口仅允许本机访问" })
    };
    Some(http::json(StatusCode::FORBIDDEN, &body))
}

fn require_method(method: &Method, expected: Method) -> Option<Response> {
    if method == expected {
        None
    } else {
        Some(http::method_not_allowed())
    }
}

fn baseline(message: Option<String>) -> TripsResponse {
    TripsResponse {
        disclaimer: ACCOUNT_TRIP_DISCLAIMER,
        checked_at: now_iso(),
        state: "logged-out",
        message,
        trips: Vec::new(),
        reminders: Vec::new(),
        warnings: Vec::new(),
        min_transfer_minutes: ACCOUNT_TRIP_MIN_TRANSFER_MINUTES,
        coverage: None,
    }
}

fn error_baseline() -> TripsResponse {
    TripsResponse {
        disclaimer: ACCOUNT_TRIP_DISCLAIMER,
        checked_at: now_iso(),
        state: "error",
        message: Some("读取本人行程失败，请稍后重试".to_string()),
        trips: Vec::new(),
        reminders: Vec::new(),
        warnings: Vec::new(),
        min_transfer_minutes: ACCOUNT_TRIP_MIN_TRANSFER_MINUTES,
        coverage: None,
    }
}

fn now_iso() -> String {
    jiff::Timestamp::now()
        .strftime("%Y-%m-%dT%H:%M:%S.%3fZ")
        .to_string()
}

fn analyze_trips(
    account: &dyn AccountRunner,
    online: &dyn OnlineRunner,
) -> Result<TripRiskResult, AccountError> {
    let parsed = account.upcoming_trips()?;
    let mut warnings = parsed.warnings.clone();
    let mut checks: HashMap<String, AccountTripCheck> = HashMap::new();
    let unique_keys: HashSet<String> = parsed
        .trips
        .iter()
        .map(trip_check_key)
        .collect::<HashSet<_>>();
    let max_online_checks = ACCOUNT_TRIP_MAX_ONLINE_CHECKS;
    let mut failed = 0usize;
    let mut checked: HashSet<String> = HashSet::new();
    for trip in &parsed.trips {
        let key = trip_check_key(trip);
        if checked.contains(&key) {
            continue;
        }
        if checked.len() >= max_online_checks {
            warnings.push(format!(
                "本次只核验前 {max_online_checks} 段，其余车次请再次检查"
            ));
            break;
        }
        checked.insert(key.clone());
        let query = OnlineQuery {
            train: trip.train.clone(),
            date: trip.travel_date.clone(),
            from: trip.from.clone(),
            to: trip.to.clone(),
        };
        match online.query(&query) {
            Ok(result) => {
                let service = if result.availability.status == "ok" {
                    "running".to_string()
                } else if result.availability.reason.as_deref() == Some("notFound") {
                    "notFound".to_string()
                } else {
                    "unknown".to_string()
                };
                checks.insert(
                    key,
                    AccountTripCheck {
                        service,
                        delay_minutes: result.punctuality.delay_minutes,
                        expected_time: result.punctuality.expected_time,
                        estimated: result.punctuality.estimated,
                        message: result.punctuality.message,
                    },
                );
            }
            Err(message) => {
                failed += 1;
                eprintln!("train-transfer account trip check: 在线核验失败：{message}");
                checks.insert(
                    key,
                    AccountTripCheck {
                        service: "unknown".to_string(),
                        message: Some("在线核验失败".to_string()),
                        ..AccountTripCheck::default()
                    },
                );
            }
        }
    }
    let reminders = build_trip_reminders(&parsed.trips, &checks, ACCOUNT_TRIP_MIN_TRANSFER_MINUTES);
    let trips_len = parsed.trips.len();
    let unique_checks = unique_keys.len();
    let checked_count = checks.len();
    Ok(TripRiskResult {
        trips: parsed.trips,
        reminders,
        warnings,
        coverage: AccountTripCoverage {
            online: true,
            trips: trips_len,
            unique_checks,
            checked: checked_count,
            failed,
            skipped: unique_checks.saturating_sub(checked_count),
            max_online_checks,
        },
    })
}
