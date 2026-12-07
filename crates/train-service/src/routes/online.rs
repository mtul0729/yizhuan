//! 在线增强路由：校验参数后查询余票、正晚点与车内换座。

use axum::body::Body;
use axum::http::header::CONTENT_LENGTH;
use axum::response::Response;
use serde::{Deserialize, Serialize};
use train_core::{
    OnlineAvailability, OnlineEnhancementResult, OnlinePunctuality, OnlineQuery, SeatChangeResult,
    dual_number_aliases, online_stops_from_train, parse_online_batch_payload, parse_online_query,
    pick_online_train_with_aliases,
};
use train_host::data::load_dual_number_aliases;
use train_host::online::SeatStops;
use train_host::online_consent;

use super::{Ctx, api_error};
use crate::http::{self, HttpError};

const ONLINE_BATCH_MAX_BYTES: usize = 64 * 1024;
const ONLINE_BATCH_CONCURRENCY: usize = 4;
const ONLINE_BATCH_BUDGET: std::time::Duration = std::time::Duration::from_secs(8);
const CONSENT_MAX_BYTES: usize = 4 * 1024;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ConsentStatus {
    enabled: bool,
    consent_version: u32,
    current_version: u32,
    message: &'static str,
}

#[derive(Deserialize)]
struct ConsentPayload {
    enabled: bool,
}

#[derive(Serialize)]
struct OnlineBatchSegment {
    query: OnlineQuery,
    result: OnlineEnhancementResult,
}

#[derive(Serialize)]
struct OnlineBatchResponse {
    segments: Vec<OnlineBatchSegment>,
}

pub(crate) async fn consent_status(ctx: &Ctx<'_>) -> Response {
    let consent = match online_consent::load(&ctx.state.options.data_dir).await {
        Ok(consent) => consent,
        Err(message) => return api_error(HttpError::bad_request(message)),
    };
    http::ok(&consent_response(consent.active(), consent.consent_version))
}

pub(crate) async fn set_consent(ctx: &Ctx<'_>, body: Body) -> Response {
    let bytes = match axum::body::to_bytes(body, CONSENT_MAX_BYTES).await {
        Ok(bytes) => bytes,
        Err(_) => return api_error(HttpError::too_large("请求体过大")),
    };
    let payload: ConsentPayload = match serde_json::from_slice(&bytes) {
        Ok(payload) => payload,
        Err(_) => return api_error(HttpError::bad_request("请求体需要 JSON")),
    };
    let consent =
        match online_consent::set_enabled(&ctx.state.options.data_dir, payload.enabled).await {
            Ok(consent) => consent,
            Err(message) => return api_error(HttpError::bad_request(message)),
        };
    ctx.state.set_online_active(consent.active());
    http::ok(&consent_response(consent.active(), consent.consent_version))
}

fn consent_response(enabled: bool, consent_version: u32) -> ConsentStatus {
    ConsentStatus {
        enabled,
        consent_version,
        current_version: online_consent::CURRENT_CONSENT_VERSION,
        message: online_consent::CONSENT_REQUIRED_MESSAGE,
    }
}

pub(crate) async fn train(ctx: &Ctx<'_>) -> Response {
    let query = match parse_online_query(
        ctx.query.get("train"),
        ctx.query.get("date"),
        ctx.query.get("from"),
        ctx.query.get("to"),
    ) {
        Ok(query) => query,
        Err(message) => return api_error(HttpError::bad_request(message)),
    };
    let fallback = query.clone();
    if !ctx.state.online_active() {
        return http::ok(&degraded_online(
            &fallback,
            online_consent::CONSENT_REQUIRED_MESSAGE,
        ));
    }
    let runner = ctx.state.online.clone();
    match runner.query(&query).await {
        Ok(result) => http::ok(&result),
        Err(message) => {
            eprintln!("yizhuan online: {message}");
            http::ok(&degraded_online(&fallback, "在线增强暂时不可用"))
        }
    }
}

pub(crate) async fn journey(ctx: &Ctx<'_>, body: Body) -> Response {
    if let Some(declared) = ctx
        .headers
        .get(CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<usize>().ok())
        && declared > ONLINE_BATCH_MAX_BYTES
    {
        return api_error(HttpError::too_large("请求体过大"));
    }
    // 每个 UTF-16 码元最多占 3 字节，先放宽到硬上限，再按 TS 的 text.length 口径判断。
    let bytes = match axum::body::to_bytes(body, ONLINE_BATCH_MAX_BYTES * 3 + 1).await {
        Ok(bytes)
            if String::from_utf8_lossy(&bytes).encode_utf16().count() <= ONLINE_BATCH_MAX_BYTES =>
        {
            bytes
        }
        _ => return api_error(HttpError::too_large("请求体过大")),
    };
    let value: serde_json::Value = match serde_json::from_slice(&bytes) {
        Ok(value) => value,
        Err(_) => return api_error(HttpError::bad_request("请求体需要 JSON")),
    };
    let queries = match parse_online_batch_payload(&value) {
        Ok(queries) => queries,
        Err(message) => return api_error(HttpError::bad_request(message)),
    };
    if !ctx.state.online_active() {
        let segments = queries
            .into_iter()
            .map(|query| OnlineBatchSegment {
                result: degraded_online(&query, online_consent::CONSENT_REQUIRED_MESSAGE),
                query,
            })
            .collect();
        return http::ok(&OnlineBatchResponse { segments });
    }
    let count = queries.len();
    let fallback_queries = queries.clone();
    let mut slots: Vec<Option<OnlineBatchSegment>> = (0..count).map(|_| None).collect();
    let mut indexed = queries.into_iter().enumerate();
    let mut tasks = tokio::task::JoinSet::new();
    let mut inflight = 0usize;
    let deadline = tokio::time::Instant::now() + ONLINE_BATCH_BUDGET;
    let mut timed_out = false;
    loop {
        while inflight < ONLINE_BATCH_CONCURRENCY {
            let Some((index, query)) = indexed.next() else {
                break;
            };
            let runner = ctx.state.online.clone();
            let input = query.clone();
            tasks.spawn(async move {
                let result = match runner.query(&input).await {
                    Ok(result) => result,
                    Err(message) => {
                        eprintln!("yizhuan online batch: {message}");
                        degraded_online(&input, "在线增强暂时不可用")
                    }
                };
                (index, OnlineBatchSegment { query, result })
            });
            inflight += 1;
        }
        if inflight == 0 {
            break;
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            timed_out = true;
            break;
        }
        tokio::select! {
            joined = tasks.join_next() => {
                let Some(joined) = joined else {
                    break;
                };
                inflight -= 1;
                match joined {
                    Ok((index, segment)) => slots[index] = Some(segment),
                    Err(error) => eprintln!("yizhuan online batch task: {error}"),
                }
            }
            _ = tokio::time::sleep(remaining) => {
                timed_out = true;
                break;
            }
        }
    }
    if timed_out {
        tasks.abort_all();
        while tasks.join_next().await.is_some() {}
    }
    let mut segments = Vec::with_capacity(count);
    for (index, slot) in slots.into_iter().enumerate() {
        let segment = slot.unwrap_or_else(|| {
            let query = fallback_queries[index].clone();
            let message = if timed_out {
                "在线批量核验超时，可稍后重试"
            } else {
                "在线增强暂时不可用"
            };
            OnlineBatchSegment {
                result: degraded_online(&query, message),
                query,
            }
        });
        segments.push(segment);
    }
    http::ok(&OnlineBatchResponse { segments })
}

pub(crate) async fn seat_change(ctx: &Ctx<'_>) -> Response {
    let query = match parse_online_query(
        ctx.query.get("train"),
        ctx.query.get("date"),
        ctx.query.get("from"),
        ctx.query.get("to"),
    ) {
        Ok(query) => query,
        Err(message) => return api_error(HttpError::bad_request(message)),
    };
    let fallback = query.clone();
    if !ctx.state.online_active() {
        return http::ok(&degraded_seat_change(
            &fallback,
            online_consent::CONSENT_REQUIRED_MESSAGE,
        ));
    }
    let stops = match ctx.state.ensure_data().await {
        Ok(data) => {
            let aliases = load_dual_number_aliases(&ctx.state.options.data_dir);
            let stops = pick_online_train_with_aliases(
                &data.timetable,
                &query.train,
                dual_number_aliases(&aliases, &query.train),
                &query.date,
                &query.from,
                &query.to,
            )
            .map(|candidate| online_stops_from_train(&data.timetable, candidate))
            .unwrap_or_default();
            SeatStops::Loaded(stops)
        }
        Err(error) => SeatStops::Failed(error.to_string()),
    };
    let runner = ctx.state.online.clone();
    match runner.seat_change(&query, stops).await {
        Ok(result) => http::ok(&result),
        Err(message) => {
            eprintln!("yizhuan seat-change: {message}");
            http::ok(&degraded_seat_change(&fallback, "车内换座查询暂时不可用"))
        }
    }
}

fn degraded_online(query: &OnlineQuery, message: &str) -> OnlineEnhancementResult {
    OnlineEnhancementResult {
        train: query.train.clone(),
        date: query.date.clone(),
        fetched_at: jiff::Timestamp::now().to_string(),
        availability: OnlineAvailability {
            status: "unavailable".to_string(),
            from: Some(query.from.clone()),
            to: Some(query.to.clone()),
            reason: Some("error".to_string()),
            exchange: None,
            items: Vec::new(),
            message: Some(message.to_string()),
        },
        punctuality: OnlinePunctuality {
            status: "unavailable".to_string(),
            delay_minutes: None,
            expected_time: None,
            expected_kind: None,
            estimated: None,
            message: Some("在线增强不可用".to_string()),
        },
        warnings: vec![message.to_string()],
    }
}

fn degraded_seat_change(query: &OnlineQuery, message: &str) -> SeatChangeResult {
    SeatChangeResult {
        train: query.train.clone(),
        date: query.date.clone(),
        from: query.from.clone(),
        to: query.to.clone(),
        fetched_at: jiff::Timestamp::now().to_string(),
        status: "unavailable".to_string(),
        message: Some(message.to_string()),
        options: Vec::new(),
        warnings: vec![message.to_string()],
    }
}
