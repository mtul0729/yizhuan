//! `POST /api/data/import`：把上传文件写入本地数据目录。

use axum::body::Body;
use axum::http::StatusCode;
use axum::response::Response;

use super::{Ctx, api_error};
use crate::dto::SavedFlag;
use crate::http::{self, HttpError};

const MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_NAME: usize = 120;

pub(crate) async fn handle(ctx: &Ctx<'_>, body: Body) -> Response {
    if !http::same_origin(ctx.headers) {
        return api_error(HttpError::forbidden("只接受同源请求"));
    }
    let name = ctx.query.trimmed("name");
    if !valid_name(&name) {
        return import_error("文件名不合法");
    }
    let bytes = match axum::body::to_bytes(body, MAX_BYTES + 1).await {
        Ok(bytes) if bytes.len() <= MAX_BYTES => bytes,
        _ => return import_error("文件超过 32 MB"),
    };
    let path = ctx.state.options.data_dir.join(&name);
    match tokio::fs::write(path, &bytes).await {
        Ok(()) => http::ok(&SavedFlag { saved: true }),
        Err(error) => super::error_response(anyhow::Error::new(error), "import"),
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.encode_utf16().count() <= MAX_NAME && !name.contains(['/', '\\'])
}

fn import_error(message: &str) -> Response {
    api_error(HttpError::new(StatusCode::INTERNAL_SERVER_ERROR, message))
}
