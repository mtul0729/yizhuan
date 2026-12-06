//! `GET/PUT/DELETE /api/data-source`：保存并校验一个 `source.json` 地址。

use axum::body::Body;
use axum::response::Response;

use super::{Ctx, api_error, error_response};
use crate::dto::SavedFlag;
use crate::http::{self, HttpError};
use train_host::data_source;
use train_host::lulutong_update::AsyncNetworkBridge;

pub(crate) async fn load(ctx: &Ctx<'_>) -> Response {
    match data_source::status(&ctx.state.options.data_dir).await {
        Ok(status) => http::ok(&status),
        Err(error) => error_response(anyhow::Error::msg(error), "data-source"),
    }
}

pub(crate) async fn save(ctx: &Ctx<'_>, body: Body) -> Response {
    if !http::same_origin(ctx.headers) {
        return api_error(HttpError::forbidden("只接受同源请求"));
    }
    let bytes = match axum::body::to_bytes(body, http::JSON_LIMIT + 1).await {
        Ok(bytes) if bytes.len() <= http::JSON_LIMIT => bytes,
        _ => return api_error(HttpError::too_large("请求体过大")),
    };
    let payload = match http::parse_json(&bytes, http::JSON_LIMIT) {
        Ok(payload) => payload,
        Err(error) => return api_error(error),
    };
    let url = payload
        .get("url")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if url.is_empty() {
        return api_error(HttpError::bad_request("数据源地址不能为空"));
    }
    let config = match data_source::resolve_url_async(&AsyncNetworkBridge, url).await {
        Ok(config) => config,
        Err(error) => return api_error(HttpError::bad_request(error)),
    };
    let path = data_source::path_for_data_dir(&ctx.state.options.data_dir);
    if let Err(error) = data_source::save_url_async(&path, url, config.kind()).await {
        return error_response(anyhow::Error::msg(error), "data-source");
    }
    match data_source::status(&ctx.state.options.data_dir).await {
        Ok(status) => http::ok(&status),
        Err(error) => error_response(anyhow::Error::msg(error), "data-source"),
    }
}

pub(crate) async fn clear(ctx: &Ctx<'_>) -> Response {
    if !http::same_origin(ctx.headers) {
        return api_error(HttpError::forbidden("只接受同源请求"));
    }
    let path = data_source::path_for_data_dir(&ctx.state.options.data_dir);
    match data_source::clear_file(&path).await {
        Ok(()) => http::ok(&SavedFlag { saved: true }),
        Err(error) => error_response(anyhow::Error::msg(error), "data-source"),
    }
}
