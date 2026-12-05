//! 进程内共享的 HTTP 客户端。
//!
//! 复用连接池与 TLS 会话；单次请求的超时由调用方通过
//! `RequestBuilder::timeout` 指定。

use std::sync::OnceLock;

use reqwest::Client as AsyncClient;
use reqwest::blocking::Client;
use reqwest::redirect::Policy;

use crate::upstream_signal::HttpResponse;

fn build(policy: Policy) -> Client {
    Client::builder()
        .redirect(policy)
        .build()
        .expect("初始化 HTTP 客户端失败")
}

/// 跟随重定向的共享客户端（最长 10 跳，与 reqwest 默认一致）。
pub(crate) fn shared() -> &'static Client {
    static CLIENT: OnceLock<Client> = OnceLock::new();
    CLIENT.get_or_init(|| build(Policy::limited(10)))
}

fn build_async(policy: Policy) -> AsyncClient {
    AsyncClient::builder()
        .redirect(policy)
        .build()
        .expect("初始化异步 HTTP 客户端失败")
}

/// 跟随重定向的共享异步客户端。
pub(crate) fn shared_async() -> &'static AsyncClient {
    static CLIENT: OnceLock<AsyncClient> = OnceLock::new();
    CLIENT.get_or_init(|| build_async(Policy::limited(10)))
}

/// 不跟随重定向的共享异步客户端。
pub(crate) fn shared_async_no_redirect() -> &'static AsyncClient {
    static CLIENT: OnceLock<AsyncClient> = OnceLock::new();
    CLIENT.get_or_init(|| build_async(Policy::none()))
}

/// 读取阻塞响应并把状态、响应头与正文一起交给调用方。
pub(crate) fn text_response(response: reqwest::blocking::Response) -> Result<HttpResponse, String> {
    let status = response.status().as_u16();
    let headers = collect_headers(response.headers());
    let body = response
        .text()
        .map(|text| text.trim_start_matches('\u{feff}').to_string())
        .map_err(|error| format!("读取响应失败：{error}"))?;
    Ok(HttpResponse {
        status,
        headers,
        body,
    })
}

/// 异步版本的响应读取；错误文案与阻塞版保持一致。
pub(crate) async fn text_response_async(
    response: reqwest::Response,
) -> Result<HttpResponse, String> {
    let status = response.status().as_u16();
    let headers = collect_headers(response.headers());
    let body = response
        .text()
        .await
        .map(|text| text.trim_start_matches('\u{feff}').to_string())
        .map_err(|error| format!("读取响应失败：{error}"))?;
    Ok(HttpResponse {
        status,
        headers,
        body,
    })
}

fn collect_headers(headers: &reqwest::header::HeaderMap) -> Vec<(String, String)> {
    headers
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_string(),
                value.to_str().unwrap_or_default().to_string(),
            )
        })
        .collect()
}
