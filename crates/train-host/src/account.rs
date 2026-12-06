//! 12306 本机扫码登录与本人订单只读访问。
//!
//! 网络、Cookie 与会话文件留在宿主层；订单字段解析和提醒规则在
//! `train_core::account`。这里不实现购票、候补或任何会改变账号状态的接口。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use train_core::{ParsedUpcomingTrips, parse_upcoming_orders};

use crate::data_source::UpstreamOrigins;
use crate::online::{HttpMethod, HttpRequest, HttpResponse, OnlineTransport};

pub(crate) const LOGIN_PAGE_PATH: &str = "/otn/resources/login.html";
pub(crate) const CREATE_QR_PATH: &str = "/passport/web/create-qr64";
pub(crate) const CHECK_QR_PATH: &str = "/passport/web/checkqr";
pub(crate) const UAMTK_PATH: &str = "/passport/web/auth/uamtk";
pub(crate) const UAMAUTHCLIENT_PATH: &str = "/otn/uamauthclient";
pub(crate) const CHECK_USER_PATH: &str = "/otn/login/checkUser";
pub(crate) const QUERY_NO_COMPLETE_PATH: &str = "/otn/queryOrder/queryMyOrderNoComplete";
pub(crate) const QUERY_ORDERS_PATH: &str = "/otn/queryOrder/queryMyOrder";
pub(crate) const ORDER_REFERER_PATH: &str = "/otn/queryOrder/initNoComplete";
pub(crate) const LOGIN_REDIRECT_PATH: &str = "/otn/passport?redirect=/otn/login/userLogin";

const ACCOUNT_TIMEOUT_MS: u64 = 10_000;
const QR_TTL_MS: i64 = 30_000;
const SESSION_TTL_MS: i64 = 4 * 60 * 60_000;
const SESSION_VERSION: u32 = 1;
const MAX_PENDING_QR: usize = 20;
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                          (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

static QR_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountStatus {
    pub logged_in: bool,
    pub username: String,
    pub logged_in_at: String,
    pub expires_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountQrStart {
    pub id: String,
    pub image: String,
    pub expires_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AccountQrStatus {
    Pending,
    Scanned,
    Confirmed,
    Expired,
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountQrPoll {
    pub status: AccountQrStatus,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<AccountStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountError {
    LoginRequired(String),
    Failed(String),
}

impl AccountError {
    pub fn message(&self) -> &str {
        match self {
            Self::LoginRequired(message) | Self::Failed(message) => message,
        }
    }
}

impl std::fmt::Display for AccountError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.message())
    }
}

impl std::error::Error for AccountError {}

pub struct AccountOptions {
    pub timeout_ms: u64,
    pub session_path: Option<PathBuf>,
    pub origins: UpstreamOrigins,
    pub now: std::sync::Arc<dyn Fn() -> i64 + Send + Sync>,
}

impl Default for AccountOptions {
    fn default() -> Self {
        Self {
            timeout_ms: ACCOUNT_TIMEOUT_MS,
            session_path: None,
            origins: UpstreamOrigins::default(),
            now: std::sync::Arc::new(|| jiff::Timestamp::now().as_millisecond()),
        }
    }
}

impl AccountOptions {
    pub fn with_session_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.session_path = Some(path.into());
        self
    }
}

#[derive(Debug, Clone)]
struct PendingQr {
    uuid: String,
    expires_at: i64,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionFile {
    version: u32,
    username: String,
    logged_in_at: i64,
    cookies: HashMap<String, String>,
}

pub struct AccountClient<T: OnlineTransport> {
    transport: T,
    options: AccountOptions,
    cookies: HashMap<String, String>,
    pending: Vec<(String, PendingQr)>,
    logged_in: bool,
    username: String,
    logged_in_at: i64,
    needs_resume: bool,
    generation: u64,
}

impl<T: OnlineTransport> AccountClient<T> {
    pub fn new(transport: T, options: AccountOptions) -> Self {
        let mut client = Self {
            transport,
            options,
            cookies: HashMap::new(),
            pending: Vec::new(),
            logged_in: false,
            username: String::new(),
            logged_in_at: 0,
            needs_resume: false,
            generation: 0,
        };
        client.load_session_file();
        client
    }

    fn now(&self) -> i64 {
        (self.options.now)()
    }

    fn timeout(&self) -> Duration {
        Duration::from_millis(self.options.timeout_ms)
    }

    pub async fn status(&mut self) -> AccountStatus {
        if self.logged_in && self.now() >= self.logged_in_at + SESSION_TTL_MS {
            self.clear_account().await;
        }
        AccountStatus {
            logged_in: self.logged_in,
            username: self.username.clone(),
            logged_in_at: iso_time(self.logged_in_at),
            expires_at: iso_time(if self.logged_in_at > 0 {
                self.logged_in_at + SESSION_TTL_MS
            } else {
                0
            }),
        }
    }

    pub async fn logout(&mut self) {
        self.clear_account().await;
    }

    pub async fn start_qr(&mut self) -> Result<AccountQrStart, String> {
        self.prune_pending();
        let create_qr = self.options.origins.kyfw_url(CREATE_QR_PATH)?;
        let login_page = self.options.origins.kyfw_url(LOGIN_PAGE_PATH)?;
        let payload = self
            .post(&create_qr, &[("appid", "otn")], &login_page, None, false)
            .await?;
        let code = number_code(&payload, "result_code");
        if !code.is_empty() && code != "0" {
            return Err(non_empty_or(message_of(&payload), "12306 生成二维码失败"));
        }
        let data = object_of(payload.get("data"));
        let uuid = first_string(&payload, &["uuid"])
            .or_else(|| first_string(data, &["uuid"]))
            .unwrap_or_default();
        let image = first_string(&payload, &["image"])
            .or_else(|| first_string(data, &["image"]))
            .unwrap_or_default();
        if uuid.is_empty() || image.is_empty() {
            return Err("12306 没有返回完整二维码".to_string());
        }
        let id = qr_id();
        let expires_at = self.now() + QR_TTL_MS;
        self.pending
            .push((id.clone(), PendingQr { uuid, expires_at }));
        Ok(AccountQrStart {
            id,
            image: if image.starts_with("data:") {
                image
            } else {
                format!("data:image/png;base64,{image}")
            },
            expires_at: iso_time(expires_at),
        })
    }

    pub async fn poll_qr(&mut self, id: &str) -> Result<AccountQrPoll, String> {
        let Some(position) = self.pending.iter().position(|(key, _)| key == id) else {
            return Ok(AccountQrPoll {
                status: AccountQrStatus::Expired,
                message: "二维码已失效，请重新生成".to_string(),
                account: None,
            });
        };
        if self.now() >= self.pending[position].1.expires_at {
            self.pending.remove(position);
            return Ok(AccountQrPoll {
                status: AccountQrStatus::Expired,
                message: "二维码已过期，请重新生成".to_string(),
                account: None,
            });
        }
        let uuid = self.pending[position].1.uuid.clone();
        let check_qr = self.options.origins.kyfw_url(CHECK_QR_PATH)?;
        let login_page = self.options.origins.kyfw_url(LOGIN_PAGE_PATH)?;
        let payload = self
            .post(
                &check_qr,
                &[("uuid", uuid.as_str()), ("appid", "otn")],
                &login_page,
                None,
                false,
            )
            .await?;
        let code = number_code(&payload, "result_code");
        match code.as_str() {
            "0" => Ok(AccountQrPoll {
                status: AccountQrStatus::Pending,
                message: "等待使用 12306 App 扫码".to_string(),
                account: None,
            }),
            "1" => Ok(AccountQrPoll {
                status: AccountQrStatus::Scanned,
                message: "已扫码，请在手机上确认登录".to_string(),
                account: None,
            }),
            "3" => {
                self.pending.remove(position);
                Ok(AccountQrPoll {
                    status: AccountQrStatus::Expired,
                    message: "二维码已过期，请重新生成".to_string(),
                    account: None,
                })
            }
            "2" => {
                self.pending.remove(position);
                match self.exchange_ticket().await {
                    Ok(account) => Ok(AccountQrPoll {
                        status: AccountQrStatus::Confirmed,
                        message: "登录成功".to_string(),
                        account: Some(account),
                    }),
                    Err(error) => {
                        self.clear_account().await;
                        Ok(AccountQrPoll {
                            status: AccountQrStatus::Error,
                            message: friendly_error(&error),
                            account: None,
                        })
                    }
                }
            }
            _ => Ok(AccountQrPoll {
                status: AccountQrStatus::Error,
                message: non_empty_or(message_of(&payload), "12306 返回未知扫码状态"),
                account: None,
            }),
        }
    }

    pub async fn upcoming_trips(&mut self) -> Result<ParsedUpcomingTrips, AccountError> {
        self.ensure_logged_in().await?;
        let no_complete = self
            .options
            .origins
            .kyfw_url(QUERY_NO_COMPLETE_PATH)
            .map_err(AccountError::Failed)?;
        let orders = self
            .options
            .origins
            .kyfw_url(QUERY_ORDERS_PATH)
            .map_err(AccountError::Failed)?;
        let referer = self
            .options
            .origins
            .kyfw_url(ORDER_REFERER_PATH)
            .map_err(AccountError::Failed)?;
        self.post(&no_complete, &[], &referer, None, true)
            .await
            .map_err(AccountError::Failed)?;
        let start = self.beijing_date(0);
        let end = self.beijing_date(30);
        let payload = self
            .post(
                &orders,
                &[
                    ("queryType", "2"),
                    ("queryStartDate", start.as_str()),
                    ("queryEndDate", end.as_str()),
                    ("query_where", "G"),
                ],
                &referer,
                None,
                true,
            )
            .await
            .map_err(AccountError::Failed)?;
        Ok(parse_upcoming_orders(&Value::Object(payload)))
    }

    async fn ensure_logged_in(&mut self) -> Result<(), AccountError> {
        self.status().await;
        if !self.logged_in {
            return Err(AccountError::LoginRequired("请先登录 12306".to_string()));
        }
        if self.needs_resume {
            let _ = self.exchange_ticket().await;
        }
        if !self.logged_in {
            return Err(AccountError::LoginRequired(
                "登录状态已失效，请重新扫码".to_string(),
            ));
        }
        let check_user = self
            .options
            .origins
            .kyfw_url(CHECK_USER_PATH)
            .map_err(AccountError::Failed)?;
        let referer = self
            .options
            .origins
            .kyfw_url(ORDER_REFERER_PATH)
            .map_err(AccountError::Failed)?;
        let payload = self
            .post(&check_user, &[], &referer, None, false)
            .await
            .map_err(|error| AccountError::Failed(format!("12306 登录状态核验失败：{error}")))?;
        let data = object_of(payload.get("data"));
        if data.get("flag").is_some_and(|value| {
            value == &Value::Bool(false)
                || value
                    .as_str()
                    .is_some_and(|text| text.eq_ignore_ascii_case("false"))
        }) {
            self.clear_account().await;
            return Err(AccountError::LoginRequired(
                "登录状态已失效，请重新扫码".to_string(),
            ));
        }
        Ok(())
    }

    async fn exchange_ticket(&mut self) -> Result<AccountStatus, String> {
        let generation = self.generation;
        let timeout = Some(Duration::from_millis(self.options.timeout_ms.max(20_000)));
        let mut last_error = String::new();
        for attempt in 0..2 {
            let result = self.exchange_ticket_once(generation, timeout).await;
            match result {
                Ok(status) => return Ok(status),
                Err(error) => {
                    last_error = error;
                    if attempt == 0 {
                        tokio::time::sleep(Duration::from_millis(400)).await;
                    }
                }
            }
        }
        Err(last_error)
    }

    async fn exchange_ticket_once(
        &mut self,
        generation: u64,
        timeout: Option<Duration>,
    ) -> Result<AccountStatus, String> {
        let uamtk = self.options.origins.kyfw_url(UAMTK_PATH)?;
        let login_page = self.options.origins.kyfw_url(LOGIN_PAGE_PATH)?;
        let redirect = self.options.origins.kyfw_url(LOGIN_REDIRECT_PATH)?;
        let uamauthclient = self.options.origins.kyfw_url(UAMAUTHCLIENT_PATH)?;
        let first = self
            .post(&uamtk, &[("appid", "otn")], &login_page, timeout, false)
            .await?;
        let ticket = ["newapptk", "apptk", "tk"]
            .iter()
            .find_map(|key| first_string(&first, &[*key]))
            .unwrap_or_default();
        if ticket.is_empty() {
            return Err("12306 没有返回登录票据".to_string());
        }
        let second = self
            .post(
                &uamauthclient,
                &[("tk", ticket.as_str())],
                &redirect,
                timeout,
                false,
            )
            .await?;
        let code = number_code(&second, "result_code");
        if !code.is_empty() && code != "0" {
            return Err(non_empty_or(message_of(&second), "12306 登录票据无效"));
        }
        if generation != self.generation {
            return Err("账号会话已变更".to_string());
        }
        let username = ["username", "unique_name", "user_name", "login_name"]
            .iter()
            .find_map(|key| first_string(&second, &[*key]))
            .unwrap_or_default();
        self.username = truncate_chars(&username, 80);
        self.logged_in = true;
        self.logged_in_at = self.now();
        self.needs_resume = false;
        self.save_session_file().await;
        Ok(self.status().await)
    }

    async fn post(
        &mut self,
        url: &str,
        form: &[(&str, &str)],
        referer: &str,
        timeout: Option<Duration>,
        allow_empty: bool,
    ) -> Result<Map<String, Value>, String> {
        let mut headers = vec![
            (
                "accept".to_string(),
                "application/json, text/javascript, */*; q=0.01".to_string(),
            ),
            ("accept-language".to_string(), "zh-CN,zh;q=0.9".to_string()),
            (
                "content-type".to_string(),
                "application/x-www-form-urlencoded; charset=UTF-8".to_string(),
            ),
            (
                "origin".to_string(),
                self.options.origins.kyfw()?.to_string(),
            ),
            ("referer".to_string(), referer.to_string()),
            ("user-agent".to_string(), USER_AGENT.to_string()),
            ("x-requested-with".to_string(), "XMLHttpRequest".to_string()),
        ];
        let cookie = self.cookie_header();
        if !cookie.is_empty() {
            headers.push(("cookie".to_string(), cookie));
        }
        let request = HttpRequest {
            method: HttpMethod::Post,
            url: url.to_string(),
            headers,
            body: Some(form_body(form)),
            timeout: timeout.unwrap_or_else(|| self.timeout()),
            follow_redirects: true,
        };
        let response = self.transport.request(&request).await?;
        self.absorb_cookies(&response);
        if !(200..300).contains(&response.status) {
            return Err(format!("12306 接口返回 HTTP {}", response.status));
        }
        let text = response.body.trim_start_matches('\u{feff}').trim();
        if text.is_empty() {
            if allow_empty {
                return Ok(Map::new());
            }
            return Err("12306 接口没有返回内容".to_string());
        }
        let value: Value =
            serde_json::from_str(text).map_err(|_| "12306 接口返回了非 JSON 数据".to_string())?;
        let payload = object_of(Some(&value));
        if payload.is_empty() {
            return Err("12306 接口返回格式不正确".to_string());
        }
        Ok(payload.clone())
    }

    fn cookie_header(&self) -> String {
        self.cookies
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect::<Vec<_>>()
            .join("; ")
    }

    fn absorb_cookies(&mut self, response: &HttpResponse) {
        for (name, value) in &response.headers {
            if !name.eq_ignore_ascii_case("set-cookie") {
                continue;
            }
            let pair = value.split(';').next().unwrap_or("").trim();
            let Some((cookie_name, cookie_value)) = pair.split_once('=') else {
                continue;
            };
            let cookie_name = cookie_name.trim();
            if cookie_name.is_empty() {
                continue;
            }
            let expired = value.to_ascii_lowercase().contains("max-age=0");
            if cookie_value.is_empty() || expired {
                self.cookies.remove(cookie_name);
            } else {
                self.cookies
                    .insert(cookie_name.to_string(), cookie_value.trim().to_string());
            }
        }
    }

    fn prune_pending(&mut self) {
        let now = self.now();
        self.pending.retain(|(_, item)| now < item.expires_at);
        while self.pending.len() >= MAX_PENDING_QR {
            self.pending.remove(0);
        }
    }

    async fn clear_account(&mut self) {
        self.generation += 1;
        self.cookies.clear();
        self.pending.clear();
        self.logged_in = false;
        self.username.clear();
        self.logged_in_at = 0;
        self.needs_resume = false;
        self.remove_session_file().await;
    }

    fn beijing_date(&self, offset_days: i64) -> String {
        let millis = self.now() + 8 * 60 * 60 * 1_000 + offset_days * 24 * 60 * 60 * 1_000;
        jiff::Timestamp::from_millisecond(millis)
            .map(|timestamp| timestamp.strftime("%Y-%m-%d").to_string())
            .unwrap_or_default()
    }

    fn session_path(&self) -> Option<&Path> {
        self.options.session_path.as_deref()
    }

    fn load_session_file(&mut self) {
        let Some(path) = self.session_path() else {
            return;
        };
        let raw = match std::fs::read_to_string(path) {
            Ok(raw) => raw,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
            Err(error) => {
                eprintln!("yizhuan account session load: {error}");
                return;
            }
        };
        let session: SessionFile = match serde_json::from_str(&raw) {
            Ok(session) => session,
            Err(_) => {
                remove_session_file_blocking(path);
                return;
            }
        };
        if session.version != SESSION_VERSION
            || session.logged_in_at <= 0
            || session.cookies.is_empty()
            || self.now() >= session.logged_in_at + SESSION_TTL_MS
        {
            remove_session_file_blocking(path);
            return;
        }
        self.cookies = session.cookies;
        self.username = truncate_chars(&session.username, 80);
        self.logged_in_at = session.logged_in_at;
        self.logged_in = true;
        self.needs_resume = true;
    }

    async fn save_session_file(&self) {
        let Some(path) = self.session_path() else {
            return;
        };
        let session = SessionFile {
            version: SESSION_VERSION,
            username: self.username.clone(),
            logged_in_at: self.logged_in_at,
            cookies: self.cookies.clone(),
        };
        let body = match serde_json::to_string(&session) {
            Ok(body) => body,
            Err(error) => {
                eprintln!("yizhuan account session save: {error}");
                return;
            }
        };
        let Some(parent) = path.parent() else {
            return;
        };
        if let Err(error) = tokio::fs::create_dir_all(parent).await {
            eprintln!("yizhuan account session save: {error}");
            return;
        }
        let temp = path.with_extension(format!(
            "tmp-{}-{}",
            std::process::id(),
            QR_SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        if let Err(error) = tokio::fs::write(&temp, body + "\n").await {
            eprintln!("yizhuan account session save: {error}");
            let _ = tokio::fs::remove_file(&temp).await;
            return;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = tokio::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o600)).await;
        }
        if let Err(error) = replace_session_file(&temp, path).await {
            eprintln!("yizhuan account session save: {error}");
            let _ = tokio::fs::remove_file(&temp).await;
        }
    }

    async fn remove_session_file(&self) {
        let Some(path) = self.session_path() else {
            return;
        };
        match tokio::fs::remove_file(path).await {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => eprintln!("yizhuan account session remove: {error}"),
        }
    }
}

async fn replace_session_file(temp: &Path, path: &Path) -> std::io::Result<()> {
    match tokio::fs::rename(temp, path).await {
        Ok(()) => Ok(()),
        #[cfg(windows)]
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::AlreadyExists | std::io::ErrorKind::PermissionDenied
            ) =>
        {
            match tokio::fs::remove_file(path).await {
                Ok(()) => {}
                Err(remove) if remove.kind() == std::io::ErrorKind::NotFound => {}
                Err(remove) => return Err(remove),
            }
            tokio::fs::rename(temp, path).await
        }
        Err(error) => Err(error),
    }
}

fn remove_session_file_blocking(path: &Path) {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => eprintln!("yizhuan account session remove: {error}"),
    }
}

fn object_of(value: Option<&Value>) -> &Map<String, Value> {
    static EMPTY: std::sync::LazyLock<Map<String, Value>> = std::sync::LazyLock::new(Map::new);
    value.and_then(Value::as_object).unwrap_or_else(|| &EMPTY)
}

fn first_string(record: &Map<String, Value>, keys: &[&str]) -> Option<String> {
    for key in keys {
        let Some(value) = record.get(*key) else {
            continue;
        };
        if value.is_null() {
            continue;
        }
        let text = match value {
            Value::String(text) => text.clone(),
            Value::Number(number) => number.to_string(),
            Value::Bool(flag) => flag.to_string(),
            _ => continue,
        };
        if !text.is_empty() {
            return Some(text);
        }
    }
    None
}

fn number_code(payload: &Map<String, Value>, key: &str) -> String {
    first_string(payload, &[key]).unwrap_or_default()
}

fn message_of(payload: &Map<String, Value>) -> String {
    truncate_chars(
        &first_string(payload, &["result_message", "msg", "message"]).unwrap_or_default(),
        160,
    )
}

fn non_empty_or(value: String, fallback: &str) -> String {
    if value.is_empty() {
        fallback.to_string()
    } else {
        value
    }
}

fn friendly_error(error: &str) -> String {
    let lower = error.to_ascii_lowercase();
    if lower.contains("timed out") || lower.contains("timeout") {
        "12306 响应超时，请刷新二维码后重试".to_string()
    } else {
        error.to_string()
    }
}

fn truncate_chars(value: &str, limit: usize) -> String {
    value.chars().take(limit).collect()
}

fn qr_id() -> String {
    let sequence = QR_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let millis = jiff::Timestamp::now().as_millisecond();
    format!("{millis:x}-{sequence:x}")
}

fn form_body(form: &[(&str, &str)]) -> String {
    form.iter()
        .map(|(key, value)| format!("{key}={}", form_encode(value)))
        .collect::<Vec<_>>()
        .join("&")
}

fn form_encode(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            output.push(byte as char);
        } else {
            output.push_str(&format!("%{byte:02X}"));
        }
    }
    output
}

fn iso_time(millis: i64) -> String {
    if millis <= 0 {
        return String::new();
    }
    jiff::Timestamp::from_millisecond(millis)
        .map(|timestamp| timestamp.strftime("%Y-%m-%dT%H:%M:%S.%3fZ").to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests;
