use std::time::Duration;

use async_trait::async_trait;
use crate::http_client;
use anyhow::Result;
use tokio::sync::Mutex as AsyncMutex;
use tokio::time::Instant;

/// 12306 的保守请求下限：进程内所有真实出站请求共享。
const MIN_REQUEST_INTERVAL: Duration = Duration::from_millis(500);

static LAST_REQUEST_START: AsyncMutex<Option<Instant>> = AsyncMutex::const_new(None);

async fn pace_request() {
    let mut last_start = LAST_REQUEST_START.lock().await;
    if let Some(previous) = *last_start {
        let elapsed = previous.elapsed();
        if elapsed < MIN_REQUEST_INTERVAL {
            tokio::time::sleep(MIN_REQUEST_INTERVAL - elapsed).await;
        }
    }
    *last_start = Some(Instant::now());
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpMethod {
    Get,
    Post,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: HttpMethod,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    pub timeout: Duration,
    pub follow_redirects: bool,
}

impl HttpRequest {
    pub(super) fn get(url: impl Into<String>, timeout: Duration) -> Self {
        Self {
            method: HttpMethod::Get,
            url: url.into(),
            headers: Vec::new(),
            body: None,
            timeout,
            follow_redirects: true,
        }
    }

    pub(super) fn post(url: impl Into<String>, body: String, timeout: Duration) -> Self {
        Self {
            method: HttpMethod::Post,
            url: url.into(),
            headers: Vec::new(),
            body: Some(body),
            timeout,
            follow_redirects: true,
        }
    }

    pub(super) fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl HttpResponse {
    pub(super) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    pub(super) fn set_cookie_header(&self) -> String {
        let mut pairs = Vec::new();
        for (name, value) in &self.headers {
            if !name.eq_ignore_ascii_case("set-cookie") {
                continue;
            }
            let pair = value.split(';').next().unwrap_or("").trim();
            if pair.contains('=') {
                pairs.push(pair.to_string());
            }
        }
        pairs.join("; ")
    }
}

/// 异步 HTTP 细节可注入，离线测试不需要真实服务。
#[async_trait]
pub trait OnlineTransport: Send + Sync {
    async fn request(&self, request: &HttpRequest) -> Result<HttpResponse, String>;
}

pub struct HttpTransport;

#[async_trait]
impl OnlineTransport for HttpTransport {
    async fn request(&self, request: &HttpRequest) -> Result<HttpResponse, String> {
        pace_request().await;
        let client = if request.follow_redirects {
            http_client::shared_async()
        } else {
            http_client::shared_async_no_redirect()
        };
        let method = match request.method {
            HttpMethod::Get => reqwest::Method::GET,
            HttpMethod::Post => reqwest::Method::POST,
        };
        let mut outgoing = client
            .request(method, &request.url)
            .timeout(request.timeout);
        for (name, value) in &request.headers {
            outgoing = outgoing.header(name, value);
        }
        let response = match &request.body {
            Some(body) => outgoing.body(body.clone()).send().await,
            None => outgoing.send().await,
        };
        let response = response.map_err(transport_message)?;
        let status = response.status().as_u16();
        let mut headers = Vec::new();
        for (name, value) in response.headers() {
            headers.push((
                name.as_str().to_string(),
                value.to_str().unwrap_or_default().to_string(),
            ));
        }
        let body = response
            .text()
            .await
            .map_err(|error| format!("读取 12306 响应失败：{error}"))?;
        Ok(HttpResponse {
            status,
            headers,
            body,
        })
    }
}

fn transport_message(error: reqwest::Error) -> String {
    if error.is_timeout() {
        "12306 请求超时".to_string()
    } else {
        format!("12306 请求失败：{error}")
    }
}
