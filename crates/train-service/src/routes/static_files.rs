//! 静态文件与 `/data/*`：路径限制、缓存头、Brotli 与 SPA 回退。

use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

use axum::body::Body;
use axum::http::header::{
    ACCEPT, ACCEPT_ENCODING, CACHE_CONTROL, CONTENT_ENCODING, CONTENT_TYPE, REFERRER_POLICY, VARY,
    X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};

use super::Ctx;
use crate::http;

pub(crate) async fn serve(ctx: &Ctx<'_>, method: &Method, pathname: &str) -> Response {
    if pathname.starts_with("/api/") {
        return http::not_found();
    }
    if method != Method::GET && method != Method::HEAD {
        return http::method_not_allowed();
    }
    if let Some(relative) = pathname.strip_prefix("/data/") {
        let Some(file) = safe_join(&ctx.state.options.data_dir, relative) else {
            return http::not_found();
        };
        if is_file(&file).await {
            return file_response(method, ctx.headers, &file, pathname).await;
        }
        return http::not_found();
    }

    let relative = pathname.trim_start_matches('/');
    if let Some(file) = safe_join(&ctx.state.options.root, relative) {
        match tokio::fs::metadata(&file).await {
            Ok(info) if info.is_file() => {
                return file_response(method, ctx.headers, &file, pathname).await;
            }
            Ok(info) if info.is_dir() => {
                let index = file.join("index.html");
                if is_file(&index).await {
                    return file_response(method, ctx.headers, &index, "/index.html").await;
                }
            }
            _ => {}
        }
    }

    let accepts_html = ctx
        .headers
        .get(ACCEPT)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.contains("text/html"));
    let looks_like_asset = Path::new(pathname).extension().is_some();
    if !looks_like_asset && accepts_html {
        let index = ctx.state.options.root.join("index.html");
        if is_file(&index).await {
            return file_response(method, ctx.headers, &index, "/index.html").await;
        }
    }
    http::not_found()
}

fn safe_join(root: &Path, relative: &str) -> Option<PathBuf> {
    let base = absolute(root);
    let mut target = base.clone();
    for component in Path::new(relative).components() {
        match component {
            Component::Normal(part) => target.push(part),
            Component::CurDir => {}
            Component::ParentDir => {
                if !target.pop() || !target.starts_with(&base) {
                    return None;
                }
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    target.starts_with(&base).then_some(target)
}

fn absolute(root: &Path) -> PathBuf {
    if root.is_absolute() {
        root.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(root))
            .unwrap_or_else(|_| root.to_path_buf())
    }
}

async fn is_file(file: &Path) -> bool {
    tokio::fs::metadata(file)
        .await
        .map(|info| info.is_file())
        .unwrap_or(false)
}

async fn file_response(
    method: &Method,
    request_headers: &HeaderMap,
    file: &Path,
    pathname: &str,
) -> Response {
    let mut headers = HeaderMap::new();
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static(content_type(pathname)),
    );
    headers.insert(
        CACHE_CONTROL,
        HeaderValue::from_static(cache_control(pathname)),
    );
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(
        REFERRER_POLICY,
        HeaderValue::from_static("strict-origin-when-cross-origin"),
    );

    let mut body_file = file.to_path_buf();
    let accepts_brotli = request_headers
        .get(ACCEPT_ENCODING)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.contains("br"));
    if accepts_brotli {
        let compressed = with_suffix(file, ".br");
        if is_file(&compressed).await {
            body_file = compressed;
            headers.insert(CONTENT_ENCODING, HeaderValue::from_static("br"));
            headers.insert(VARY, HeaderValue::from_static("accept-encoding"));
        }
    }

    if method == Method::HEAD {
        return (headers, StatusCode::OK).into_response();
    }
    match tokio::fs::read(&body_file).await {
        Ok(bytes) => (headers, Body::from(bytes)).into_response(),
        Err(error) => {
            eprintln!("train-transfer static: {error}");
            http::text(StatusCode::INTERNAL_SERVER_ERROR, "internal error\n")
        }
    }
}

fn with_suffix(file: &Path, suffix: &str) -> PathBuf {
    let mut name = file.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

fn content_type(pathname: &str) -> &'static str {
    let extension = Path::new(pathname)
        .extension()
        .and_then(OsStr::to_str)
        .map(str::to_ascii_lowercase);
    match extension.as_deref() {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("webmanifest") => "application/manifest+json; charset=utf-8",
        Some("txt") => "text/plain; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("ico") => "image/x-icon",
        Some("map") => "application/json; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn cache_control(pathname: &str) -> &'static str {
    if pathname.starts_with("/data/") {
        "public, max-age=86400, stale-while-revalidate=604800"
    } else {
        "no-cache"
    }
}
