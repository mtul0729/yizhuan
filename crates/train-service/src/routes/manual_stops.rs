//! `GET/PUT /api/manual-stops`：读取或覆盖手动补站，写入后立即重载时刻表。

use axum::body::Body;
use axum::response::Response;
use serde::{Deserialize, Serialize};
use train_core::ManualStop;

use super::{Ctx, api_error};
use crate::dto::SavedCount;
use crate::http::{self, HttpError, JSON_LIMIT};

const MAX_STOPS: usize = 5000;

#[derive(Serialize)]
struct ManualStopsPayload {
    stops: Vec<ManualStop>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManualStopInput {
    code: String,
    station: String,
    arr: i32,
    dep: i32,
    day: i32,
}

impl ManualStopInput {
    fn into_stop(self) -> ManualStop {
        ManualStop {
            code: self.code,
            station: self.station,
            arr: self.arr,
            dep: self.dep,
            day: self.day,
            source_line: 0,
            source: "手动停靠站.txt".to_string(),
            checked_at: String::new(),
        }
    }
}

pub(crate) async fn load(ctx: &Ctx<'_>) -> Response {
    let stops = train_host::data::read_manual_stops_async(&ctx.state.options.data_dir).await;
    http::ok(&ManualStopsPayload { stops })
}

pub(crate) async fn save(ctx: &Ctx<'_>, body: Body) -> Response {
    if !http::same_origin(ctx.headers) {
        return api_error(HttpError::forbidden("只接受同源请求"));
    }
    let bytes = match axum::body::to_bytes(body, JSON_LIMIT + 1).await {
        Ok(bytes) if bytes.len() <= JSON_LIMIT => bytes,
        _ => return api_error(HttpError::too_large("请求体过大")),
    };
    let value = match http::parse_json(&bytes, JSON_LIMIT) {
        Ok(value) => value,
        Err(error) => return api_error(error),
    };
    let Some(stops) = value.get("stops").and_then(serde_json::Value::as_array) else {
        return api_error(HttpError::bad_request("stops 需要数组"));
    };
    if stops.len() > MAX_STOPS {
        return api_error(HttpError::bad_request("stops 需要数组"));
    }
    let stops = match serde_json::from_value::<Vec<ManualStopInput>>(serde_json::Value::Array(
        stops.clone(),
    )) {
        Ok(stops) => stops
            .into_iter()
            .map(ManualStopInput::into_stop)
            .collect::<Vec<_>>(),
        Err(_) => return api_error(HttpError::bad_request("stops 需要数组")),
    };
    if let Err(error) =
        train_host::data::write_manual_stops_async(&ctx.state.options.data_dir, &stops).await
    {
        return super::error_response(error, "manual-stops");
    }
    if let Err(error) = ctx.state.reload().await {
        return super::error_response(error, "manual-stops");
    }
    let saved = train_host::data::read_manual_stops_async(&ctx.state.options.data_dir)
        .await
        .len();
    http::ok(&SavedCount { saved })
}
