//! `GET/PUT /api/settings`：读取或覆盖设置文件原文。

use std::io::ErrorKind;

use axum::body::Body;
use axum::http::StatusCode;
use axum::response::Response;

use super::{Ctx, api_error, error_response};
use crate::dto::SavedFlag;
use crate::http::{self, HttpError};

const TEXT_LIMIT: usize = 256 * 1024;
const BODY_LIMIT: usize = 1024 * 1024;

pub(crate) async fn load(ctx: &Ctx<'_>) -> Response {
    let path = &ctx.state.options.settings_path;
    match tokio::fs::read_to_string(path).await {
        Ok(text) => http::text_no_store(StatusCode::OK, text),
        Err(error) if error.kind() == ErrorKind::NotFound => {
            http::text_no_store(StatusCode::OK, "")
        }
        Err(error) => error_response(anyhow::Error::new(error), "settings"),
    }
}

pub(crate) async fn save(ctx: &Ctx<'_>, body: Body) -> Response {
    if !http::same_origin(ctx.headers) {
        return api_error(HttpError::forbidden("只接受同源请求"));
    }
    let bytes = match axum::body::to_bytes(body, BODY_LIMIT + 1).await {
        Ok(bytes) if bytes.len() <= BODY_LIMIT => bytes,
        _ => return api_error(HttpError::too_large("设置文件过大")),
    };
    let text = String::from_utf8_lossy(&bytes);
    if text.encode_utf16().count() > TEXT_LIMIT {
        return api_error(HttpError::too_large("设置文件过大"));
    }
    let path = &ctx.state.options.settings_path;
    if let Some(parent) = path.parent()
        && let Err(error) = tokio::fs::create_dir_all(parent).await
    {
        return error_response(anyhow::Error::new(error), "settings");
    }
    match tokio::fs::write(path, text.as_bytes()).await {
        Ok(()) => http::ok(&SavedFlag { saved: true }),
        Err(error) => error_response(anyhow::Error::new(error), "settings"),
    }
}
