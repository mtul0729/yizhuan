//! HTTP 公共工具：统一 JSON 输出、请求体上限、同源与本机校验。

use axum::body::Bytes;
use std::net::{IpAddr, SocketAddr};

use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::Value;

pub const JSON_LIMIT: usize = 256 * 1024;
pub const SEARCH_LIMIT: usize = 512 * 1024;
pub const ONLINE_BATCH_LIMIT: usize = 64 * 1024;
pub const ACCOUNT_POLL_LIMIT: usize = 4 * 1024;

#[derive(Debug)]
pub struct HttpError {
    pub status: StatusCode,
    pub message: String,
}

impl HttpError {
    pub fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }

    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, message)
    }

    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, message)
    }

    pub fn too_large(message: impl Into<String>) -> Self {
        Self::new(StatusCode::PAYLOAD_TOO_LARGE, message)
    }
}

impl IntoResponse for HttpError {
    fn into_response(self) -> Response {
        json(self.status, &serde_json::json!({ "error": self.message }))
    }
}

pub type ApiResult<T> = Result<T, HttpError>;

pub fn json<T: Serialize>(status: StatusCode, body: &T) -> Response {
    let text = serde_json::to_string(body).unwrap_or_else(|_| "{}".to_string()) + "\n";
    (
        status,
        [
            (header::CONTENT_TYPE, "application/json; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        text,
    )
        .into_response()
}

pub fn ok<T: Serialize>(body: &T) -> Response {
    json(StatusCode::OK, body)
}

pub fn text(status: StatusCode, body: impl Into<String>) -> Response {
    (
        status,
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        body.into(),
    )
        .into_response()
}

pub fn text_no_store(status: StatusCode, body: impl Into<String>) -> Response {
    (
        status,
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        body.into(),
    )
        .into_response()
}

pub fn not_found() -> Response {
    text(StatusCode::NOT_FOUND, "not found\n")
}

pub fn method_not_allowed() -> Response {
    text(StatusCode::METHOD_NOT_ALLOWED, "method not allowed\n")
}

pub fn require_method(method: &Method, expected: &[Method]) -> ApiResult<()> {
    if expected.iter().any(|item| item == method) {
        Ok(())
    } else {
        Err(HttpError::new(
            StatusCode::METHOD_NOT_ALLOWED,
            "method not allowed",
        ))
    }
}

/// 同源写接口；没有 Origin 的 CLI / 测试请求照常放行。
///
/// `Origin` 只与请求的 `Host` 头比较。origin-form 请求没有 authority，
/// 不能拿 `Uri::authority()` 判断，否则本地页面会被误判为跨源。
pub fn same_origin(headers: &HeaderMap) -> bool {
    if let Some(site) = headers.get("sec-fetch-site").and_then(|v| v.to_str().ok())
        && site != "same-origin"
        && site != "none"
    {
        return false;
    }
    let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else {
        return true;
    };
    let Some(origin_host) = origin_host(origin) else {
        return false;
    };
    let Some(host) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    host.trim().eq_ignore_ascii_case(origin_host.trim())
}

fn origin_host(origin: &str) -> Option<&str> {
    let (scheme, rest) = origin.split_once("://")?;
    if scheme != "http" && scheme != "https" {
        return None;
    }
    if rest.is_empty() || rest.contains(['/', '?', '#', ' ']) {
        return None;
    }
    Some(rest)
}

/// 账号接口只允许真实回环 peer；代理头不可信，没有 peer（测试）时按本机处理。
pub fn local_request(peer: Option<SocketAddr>) -> bool {
    let Some(peer) = peer else {
        return true;
    };
    match peer.ip() {
        IpAddr::V4(address) => address.is_loopback(),
        IpAddr::V6(address) => match address.to_ipv4_mapped() {
            Some(mapped) => mapped.is_loopback(),
            None => address.is_loopback(),
        },
    }
}

pub fn parse_json(bytes: &Bytes, limit: usize) -> ApiResult<Value> {
    if bytes.len() > limit {
        return Err(HttpError::too_large("请求体过大"));
    }
    serde_json::from_slice(bytes).map_err(|_| HttpError::bad_request("请求体需要 JSON"))
}

pub fn json_string(body: &Value) -> String {
    serde_json::to_string(body).unwrap_or_else(|_| "null".to_string())
}
