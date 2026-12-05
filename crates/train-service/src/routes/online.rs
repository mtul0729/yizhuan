//! 在线增强路由：校验参数后查询余票、正晚点与车内换座。

use axum::body::Body;
use axum::http::header::CONTENT_LENGTH;
use axum::response::Response;
use serde::Serialize;
use train_core::{
    OnlineAvailability, OnlineEnhancementResult, OnlinePunctuality, OnlineQuery, SeatChangeResult,
    online_stops_from_train, parse_online_batch_payload, parse_online_query, pick_online_train,
};
use train_host::online::SeatStops;

use super::{Ctx, api_error};
use crate::http::{self, HttpError};

const ONLINE_BATCH_MAX_BYTES: usize = 64 * 1024;

#[derive(Serialize)]
struct OnlineBatchSegment {
    query: OnlineQuery,
    result: OnlineEnhancementResult,
}

#[derive(Serialize)]
struct OnlineBatchResponse {
    segments: Vec<OnlineBatchSegment>,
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
    let runner = ctx.state.online.clone();
    match tokio::task::spawn_blocking(move || runner.query(&query)).await {
        Ok(Ok(result)) => http::ok(&result),
        Ok(Err(message)) => {
            eprintln!("train-transfer online: {message}");
            http::ok(&degraded_online(&fallback, "在线增强暂时不可用"))
        }
        Err(error) => {
            eprintln!("train-transfer online: {error}");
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
    let mut handles = Vec::with_capacity(queries.len());
    for query in queries {
        let runner = ctx.state.online.clone();
        let input = query.clone();
        handles.push((
            query,
            tokio::task::spawn_blocking(move || runner.query(&input)),
        ));
    }
    let mut segments = Vec::with_capacity(handles.len());
    for (query, handle) in handles {
        let result = match handle.await {
            Ok(Ok(result)) => result,
            Ok(Err(message)) => {
                eprintln!("train-transfer online batch: {message}");
                degraded_online(&query, "在线增强暂时不可用")
            }
            Err(error) => {
                eprintln!("train-transfer online batch: {error}");
                degraded_online(&query, "在线增强暂时不可用")
            }
        };
        segments.push(OnlineBatchSegment { query, result });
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
    let stops = match ctx.state.ensure_data().await {
        Ok(data) => {
            let stops = pick_online_train(
                &data.timetable,
                &query.train,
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
    match tokio::task::spawn_blocking(move || runner.seat_change(&query, stops)).await {
        Ok(Ok(result)) => http::ok(&result),
        Ok(Err(message)) => {
            eprintln!("train-transfer seat-change: {message}");
            http::ok(&degraded_seat_change(&fallback, "车内换座查询暂时不可用"))
        }
        Err(error) => {
            eprintln!("train-transfer seat-change: {error}");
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
