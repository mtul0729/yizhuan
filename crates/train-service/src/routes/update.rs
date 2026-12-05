//! `POST /api/update`：校验服务日与开关，再交给可注入的执行器。

use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::response::Response;
use serde::Serialize;
use train_core::{UpdateOutcome, is_iso_date};

use super::{Ctx, api_error, error_response};
use crate::http::{self, HttpError};
use crate::update_runner::UpdateRequest;

#[derive(Serialize)]
struct UpdateResponse {
    #[serde(flatten)]
    outcome: UpdateOutcome,
    logs: Vec<String>,
}

pub(crate) async fn handle(ctx: &Ctx<'_>, body: Body) -> Response {
    if !http::same_origin(ctx.headers) {
        return api_error(HttpError::forbidden("只接受同源请求"));
    }
    let bytes = match read_body(body).await {
        Ok(bytes) => bytes,
        Err(error) => return api_error(error),
    };
    let payload = match http::parse_json(&bytes, http::JSON_LIMIT) {
        Ok(payload) => payload,
        Err(error) => return api_error(error),
    };
    let service_date = payload
        .get("serviceDate")
        .map(json_scalar)
        .unwrap_or_default();
    if !is_iso_date(&service_date) {
        return api_error(HttpError::bad_request("serviceDate 需要 YYYY-MM-DD"));
    }
    let request = UpdateRequest {
        service_date,
        include_temp: payload.get("includeTemp") == Some(&serde_json::Value::Bool(true)),
        add_stations: payload.get("addStations") == Some(&serde_json::Value::Bool(true)),
        now_ms: now_millis(),
    };
    let runner = ctx.state.update.clone();
    let _write = ctx.state.write_lock.lock().await;
    match tokio::task::spawn_blocking(move || runner.update(&request)).await {
        Ok(Ok(report)) => {
            if report.outcome.success
                && let Err(error) = ctx.state.reload_locked().await
            {
                return error_response(error, "update");
            }
            http::ok(&UpdateResponse {
                outcome: report.outcome,
                logs: report.logs,
            })
        }
        Ok(Err(message)) => http::json(
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            &serde_json::json!({ "error": message }),
        ),
        Err(error) => http::json(
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            &serde_json::json!({ "error": format!("更新任务失败：{error}") }),
        ),
    }
}

async fn read_body(body: Body) -> Result<axum::body::Bytes, HttpError> {
    match axum::body::to_bytes(body, http::JSON_LIMIT + 1).await {
        Ok(bytes) if bytes.len() > http::JSON_LIMIT => Err(HttpError::too_large("请求体过大")),
        Ok(bytes) => Ok(bytes),
        Err(_) => Err(HttpError::too_large("请求体过大")),
    }
}

fn json_scalar(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(text) => text.clone(),
        serde_json::Value::Number(number) => number.to_string(),
        serde_json::Value::Bool(value) => value.to_string(),
        _ => String::new(),
    }
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}
