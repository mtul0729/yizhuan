use std::time::Duration;

use anyhow::Result;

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

/// HTTP 细节可注入，离线测试不需要真实服务。
pub trait OnlineTransport: Send + Sync {
    fn request(&self, request: &HttpRequest) -> Result<HttpResponse, String>;
}

pub struct UreqTransport;

impl OnlineTransport for UreqTransport {
    fn request(&self, request: &HttpRequest) -> Result<HttpResponse, String> {
        let agent = ureq::AgentBuilder::new()
            .redirects(if request.follow_redirects { 5 } else { 0 })
            .build();
        let method = match request.method {
            HttpMethod::Get => "GET",
            HttpMethod::Post => "POST",
        };
        let mut outgoing = agent.request(method, &request.url).timeout(request.timeout);
        for (name, value) in &request.headers {
            outgoing = outgoing.set(name, value);
        }
        let result = match &request.body {
            Some(body) => outgoing.send_string(body),
            None => outgoing.call(),
        };
        let response = match result {
            Ok(response) => response,
            Err(ureq::Error::Status(_, response)) => response,
            Err(error) => return Err(transport_message(error)),
        };
        let status = response.status();
        let mut headers = Vec::new();
        for name in response.headers_names() {
            for value in response.all(&name) {
                headers.push((name.clone(), value.to_string()));
            }
        }
        let body = response
            .into_string()
            .map_err(|error| format!("读取 12306 响应失败：{error}"))?;
        Ok(HttpResponse {
            status,
            headers,
            body,
        })
    }
}

fn transport_message(error: ureq::Error) -> String {
    let text = error.to_string();
    let lower = text.to_ascii_lowercase();
    if lower.contains("timed out") || lower.contains("timeout") {
        "12306 请求超时".to_string()
    } else {
        format!("12306 请求失败：{text}")
    }
}
