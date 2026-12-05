//! 12306 上游响应分类。
//!
//! 这一层只把 HTTP 状态、`Retry-After`、登录跳转和业务错误码归类，不决定
//! 重试、退避或用户文案。现有调用点暂时保持原来的请求次数与降级行为；后续
//! 的自适应节流只消费这里的 [`UpstreamSignal`]。

use std::time::Duration;

/// 一次上游响应的最小公共形状。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl HttpResponse {
    /// 按名称读取响应头，大小写不敏感。
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// 计算这条响应传递出的上游信号；纯函数，不产生副作用。
    pub fn signal(&self) -> UpstreamSignal {
        classify(
            self.status,
            self.header("retry-after"),
            self.header("location"),
            &self.body,
        )
    }

    /// 合并响应中的 `Set-Cookie`，供账号会话复用。
    pub fn set_cookie_header(&self) -> String {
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

/// 上游响应当前表达出的语义。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpstreamSignal {
    /// 响应可正常消费。
    Ok,
    /// 上游要求降低请求频率。
    RateLimited {
        status: u16,
        retry_after: Option<Duration>,
    },
    /// 上游暂时不可用，稍后重试有意义。
    Transient { status: u16 },
    /// 需要登录或会话已失效。
    AuthRequired { status: u16 },
    /// 请求本身或资源问题，重试无意义。
    Permanent { status: u16 },
}

impl UpstreamSignal {
    /// 是否属于应当降低上游压力的信号。
    pub fn is_rate_limited(self) -> bool {
        matches!(self, Self::RateLimited { .. })
    }

    /// 上游建议的冷却时间，仅来自合法的 `Retry-After` 秒数。
    pub fn retry_after(self) -> Option<Duration> {
        match self {
            Self::RateLimited { retry_after, .. } => retry_after,
            _ => None,
        }
    }
}

/// 将一次响应归类为可消费的信号。
///
/// 分类顺序刻意保持稳定：登录跳转优先于状态码，明确的限流状态优先于通用
/// 4xx/5xx，业务错误码 `M0003` 只作为最后一层补充。
pub fn classify(
    status: u16,
    retry_after: Option<&str>,
    location: Option<&str>,
    body: &str,
) -> UpstreamSignal {
    if location.is_some_and(is_login_location) {
        return UpstreamSignal::AuthRequired { status };
    }
    match status {
        401 => UpstreamSignal::AuthRequired { status },
        429 => UpstreamSignal::RateLimited {
            status,
            retry_after: parse_retry_after(retry_after),
        },
        403 | 412 => UpstreamSignal::RateLimited {
            status,
            retry_after: parse_retry_after(retry_after),
        },
        500..=599 => UpstreamSignal::Transient { status },
        400..=499 => UpstreamSignal::Permanent { status },
        _ if body.contains("M0003") => UpstreamSignal::RateLimited {
            status,
            retry_after: parse_retry_after(retry_after),
        },
        _ => UpstreamSignal::Ok,
    }
}

fn is_login_location(location: &str) -> bool {
    let lower = location.to_ascii_lowercase();
    lower.contains("login") || lower.contains("passport")
}

fn parse_retry_after(value: Option<&str>) -> Option<Duration> {
    value?.trim().parse::<u64>().ok().map(Duration::from_secs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_and_not_modified_responses_are_ok() {
        assert_eq!(classify(200, None, None, "{}"), UpstreamSignal::Ok);
        assert_eq!(classify(204, None, None, ""), UpstreamSignal::Ok);
        assert_eq!(classify(304, None, None, ""), UpstreamSignal::Ok);
    }

    #[test]
    fn rate_limit_statuses_keep_retry_after() {
        assert_eq!(
            classify(429, Some("3"), None, ""),
            UpstreamSignal::RateLimited {
                status: 429,
                retry_after: Some(Duration::from_secs(3)),
            }
        );
        assert_eq!(
            classify(403, None, None, ""),
            UpstreamSignal::RateLimited {
                status: 403,
                retry_after: None,
            }
        );
        assert_eq!(
            classify(412, Some("not-a-number"), None, ""),
            UpstreamSignal::RateLimited {
                status: 412,
                retry_after: None,
            }
        );
    }

    #[test]
    fn business_rate_limit_code_is_classified() {
        assert_eq!(
            classify(200, None, None, r#"{"messages":[{"code":"M0003"}]}"#),
            UpstreamSignal::RateLimited {
                status: 200,
                retry_after: None,
            }
        );
    }

    #[test]
    fn auth_redirect_and_unauthorized_are_auth_required() {
        assert_eq!(
            classify(302, None, Some("https://kyfw.12306.cn/otn/login/init"), ""),
            UpstreamSignal::AuthRequired { status: 302 }
        );
        assert_eq!(
            classify(401, None, None, ""),
            UpstreamSignal::AuthRequired { status: 401 }
        );
    }

    #[test]
    fn server_and_client_errors_are_distinguished() {
        assert_eq!(
            classify(503, None, None, ""),
            UpstreamSignal::Transient { status: 503 }
        );
        assert_eq!(
            classify(404, None, None, ""),
            UpstreamSignal::Permanent { status: 404 }
        );
    }

    #[test]
    fn response_headers_are_case_insensitive() {
        let response = HttpResponse {
            status: 429,
            headers: vec![("Retry-After".to_string(), "7".to_string())],
            body: String::new(),
        };
        assert_eq!(response.header("retry-after"), Some("7"));
        assert_eq!(
            response.signal().retry_after(),
            Some(Duration::from_secs(7))
        );
    }
}
