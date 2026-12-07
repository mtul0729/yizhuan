use std::fs;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Request, StatusCode};
use http_body_util::BodyExt;
use tower::ServiceExt;

use train_core::{
    ACCOUNT_TRIP_DISCLAIMER, AccountTripSegment, OnlineAvailability, OnlineEnhancementResult,
    OnlinePunctuality, OnlineQuery, ParsedUpcomingTrips, SeatChangeResult,
};
use train_host::account::{
    AccountError, AccountQrPoll, AccountQrStart, AccountQrStatus, AccountStatus,
};
use train_host::online::SeatStops;
use train_service::{AccountRunner, AppState, OnlineRunner, ServerOptions, app};

macro_rules! skip_without_data {
    () => {
        if train_testkit::data_dir().is_none() {
            eprintln!("跳过：未找到测试数据。请用 YIZHUAN_TEST_DATA_DIR 或 data/base 提供。");
            return;
        }
    };
}

struct TempTree(PathBuf);

impl Drop for TempTree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct FakeAccount {
    logged_in: Mutex<bool>,
    trips: Mutex<Option<Result<ParsedUpcomingTrips, AccountError>>>,
    qr: Mutex<Option<Result<AccountQrStart, String>>>,
    poll: Mutex<Option<Result<AccountQrPoll, String>>>,
    poll_ids: Mutex<Vec<String>>,
}

impl FakeAccount {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            logged_in: Mutex::new(true),
            trips: Mutex::new(None),
            qr: Mutex::new(None),
            poll: Mutex::new(None),
            poll_ids: Mutex::new(Vec::new()),
        })
    }

    fn with_trips(self: Arc<Self>, trips: Result<ParsedUpcomingTrips, AccountError>) -> Arc<Self> {
        *self.trips.lock().unwrap() = Some(trips);
        self
    }

    fn with_qr(self: Arc<Self>, result: Result<AccountQrStart, String>) -> Arc<Self> {
        *self.qr.lock().unwrap() = Some(result);
        self
    }

    fn with_poll(self: Arc<Self>, result: Result<AccountQrPoll, String>) -> Arc<Self> {
        *self.poll.lock().unwrap() = Some(result);
        self
    }

    fn poll_ids(&self) -> Vec<String> {
        self.poll_ids.lock().unwrap().clone()
    }

    fn status(&self) -> AccountStatus {
        AccountStatus {
            logged_in: *self.logged_in.lock().unwrap(),
            username: "张三".to_string(),
            logged_in_at: "2026-12-02T01:00:00.000Z".to_string(),
            expires_at: "2026-12-02T05:00:00.000Z".to_string(),
        }
    }
}

#[async_trait]
impl AccountRunner for FakeAccount {
    async fn status(&self) -> AccountStatus {
        FakeAccount::status(self)
    }

    async fn start_qr(&self) -> Result<AccountQrStart, String> {
        self.qr.lock().unwrap().take().unwrap_or_else(|| {
            Ok(AccountQrStart {
                id: "qr-id".to_string(),
                image: "qr-image".to_string(),
                expires_at: "2026-12-02T01:00:30.000Z".to_string(),
            })
        })
    }

    async fn poll_qr(&self, id: &str) -> Result<AccountQrPoll, String> {
        self.poll_ids.lock().unwrap().push(id.to_string());
        self.poll.lock().unwrap().take().unwrap_or_else(|| {
            Ok(AccountQrPoll {
                status: AccountQrStatus::Confirmed,
                message: "登录成功".to_string(),
                account: Some(FakeAccount::status(self)),
            })
        })
    }

    async fn logout(&self) {
        *self.logged_in.lock().unwrap() = false;
    }

    async fn upcoming_trips(&self) -> Result<ParsedUpcomingTrips, AccountError> {
        self.trips.lock().unwrap().take().unwrap_or_else(|| {
            Ok(ParsedUpcomingTrips {
                trips: vec![sample_trip()],
                warnings: Vec::new(),
            })
        })
    }
}

struct FakeOnline {
    results: Mutex<Vec<Result<OnlineEnhancementResult, String>>>,
    calls: Mutex<Vec<OnlineQuery>>,
}

impl FakeOnline {
    fn ready(result: OnlineEnhancementResult) -> Arc<Self> {
        Arc::new(Self {
            results: Mutex::new(vec![Ok(result)]),
            calls: Mutex::new(Vec::new()),
        })
    }

    fn failing(message: &str) -> Arc<Self> {
        Arc::new(Self {
            results: Mutex::new(vec![Err(message.to_string())]),
            calls: Mutex::new(Vec::new()),
        })
    }

    fn calls(&self) -> Vec<OnlineQuery> {
        self.calls.lock().unwrap().clone()
    }
}

#[async_trait]
impl OnlineRunner for FakeOnline {
    async fn query(&self, query: &OnlineQuery) -> Result<OnlineEnhancementResult, String> {
        self.calls.lock().unwrap().push(query.clone());
        self.results
            .lock()
            .unwrap()
            .pop()
            .expect("在线核验结果未配置")
    }

    async fn seat_change(
        &self,
        _query: &OnlineQuery,
        _stops: SeatStops,
    ) -> Result<SeatChangeResult, String> {
        Err("未配置".to_string())
    }
}

fn fixture_dir() -> PathBuf {
    train_testkit::data_dir()
        .expect("测试需要本机数据包")
        .canonicalize()
        .unwrap()
}

fn test_state(
    label: &str,
    account: Arc<FakeAccount>,
    online: Arc<dyn OnlineRunner>,
) -> (Arc<AppState>, TempTree) {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "train-service-account-{label}-{}-{nonce}",
        std::process::id()
    ));
    let options = ServerOptions {
        host: "127.0.0.1".to_string(),
        port: 0,
        root: root.clone(),
        data_dir: fixture_dir(),
        cache_dir: root.join("cache"),
        backup_dir: root.join("backup"),
        settings_path: root.join("设置.ini"),
    };
    let state = Arc::new(
        AppState::builder(options)
            .online(online)
            .account(account)
            .online_enabled(true)
            .build()
            .unwrap(),
    );
    (state, TempTree(root))
}

async fn send(
    state: Arc<AppState>,
    method: &str,
    uri: &str,
    body: Option<&str>,
    headers: &[(&str, &str)],
    peer: Option<SocketAddr>,
) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut builder = Request::builder().method(method).uri(uri);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let mut request = builder
        .body(body.map_or_else(Body::empty, |text| Body::from(text.to_string())))
        .unwrap();
    if let Some(peer) = peer {
        request.extensions_mut().insert(ConnectInfo(peer));
    }
    let response = app(state).oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, headers, bytes.to_vec())
}

fn parse_body(bytes: &[u8]) -> serde_json::Value {
    if bytes.is_empty() {
        return serde_json::Value::Null;
    }
    serde_json::from_slice(bytes)
        .unwrap_or_else(|_| serde_json::Value::String(String::from_utf8_lossy(bytes).into_owned()))
}

async fn send_json(
    state: Arc<AppState>,
    method: &str,
    uri: &str,
    body: Option<&str>,
) -> (StatusCode, serde_json::Value) {
    let (status, _, bytes) = send(state, method, uri, body, &[], None).await;
    (status, parse_body(&bytes))
}

fn sample_trip() -> AccountTripSegment {
    AccountTripSegment {
        order_index: 0,
        train: "G1".to_string(),
        travel_date: "2026-12-05".to_string(),
        from: "北京南".to_string(),
        to: "上海虹桥".to_string(),
        depart_time: "06:30".to_string(),
        arrive_time: "12:30".to_string(),
        arrive_date: "2026-12-05".to_string(),
        status: "已支付".to_string(),
        seat_type: "二等座".to_string(),
    }
}

fn sample_online(train: &str) -> OnlineEnhancementResult {
    OnlineEnhancementResult {
        train: train.to_string(),
        date: "2026-12-05".to_string(),
        fetched_at: "2026-12-02T00:00:00Z".to_string(),
        availability: OnlineAvailability {
            status: "ok".to_string(),
            from: Some("北京南".to_string()),
            to: Some("上海虹桥".to_string()),
            reason: None,
            exchange: Some(false),
            items: Vec::new(),
            message: None,
        },
        punctuality: OnlinePunctuality {
            status: "delayed".to_string(),
            delay_minutes: Some(20),
            expected_time: Some("12:50".to_string()),
            expected_kind: None,
            estimated: Some(true),
            message: None,
        },
        warnings: Vec::new(),
    }
}

#[tokio::test]
async fn local_session_qr_poll_trips_and_logout() {
    skip_without_data!();
    let account = FakeAccount::new();
    let online = FakeOnline::ready(sample_online("G1"));
    let (state, _temp) = test_state("happy", account.clone(), online.clone());

    let (status, body) = send_json(state.clone(), "GET", "/api/account/status", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["loggedIn"], true);
    assert_eq!(body["username"], "张三");
    assert_eq!(body["loggedInAt"], "2026-12-02T01:00:00.000Z");

    let (status, body) = send_json(state.clone(), "POST", "/api/account/qr", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["id"], "qr-id");
    assert_eq!(body["image"], "qr-image");
    assert_eq!(body["expiresAt"], "2026-12-02T01:00:30.000Z");

    let (status, _, body) = send(
        state.clone(),
        "POST",
        "/api/account/qr/poll",
        Some(r#"{"id":"qr-id"}"#),
        &[("content-type", "application/json")],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let body = parse_body(&body);
    assert_eq!(body["status"], "confirmed");
    assert_eq!(body["message"], "登录成功");
    assert_eq!(body["account"]["loggedIn"], true);
    assert_eq!(account.poll_ids(), vec!["qr-id".to_string()]);

    let (status, _, bytes) =
        send(state.clone(), "GET", "/api/account/trips", None, &[], None).await;
    assert_eq!(status, StatusCode::OK);
    let body = parse_body(&bytes);
    assert_eq!(body["state"], "ok");
    assert_eq!(body["disclaimer"], ACCOUNT_TRIP_DISCLAIMER);
    assert_eq!(body["minTransferMinutes"], 15);
    assert_eq!(body["trips"].as_array().unwrap().len(), 1);
    assert_eq!(body["trips"][0]["train"], "G1");
    assert_eq!(body["reminders"][0]["kind"], "delay");
    assert!(
        body["reminders"][0]["message"]
            .as_str()
            .unwrap()
            .contains("晚点 20 分钟")
    );
    assert_eq!(
        body["coverage"],
        serde_json::json!({
            "online": true,
            "trips": 1,
            "uniqueChecks": 1,
            "checked": 1,
            "failed": 0,
            "skipped": 0,
            "maxOnlineChecks": 6,
        })
    );
    let text = String::from_utf8(bytes).unwrap();
    for sensitive in ["passenger", "ticketNo", "ticket_no", "allEncStr", "idCard"] {
        assert!(!text.contains(sensitive), "响应不应包含 {sensitive}");
    }
    assert_eq!(
        online.calls(),
        vec![OnlineQuery {
            train: "G1".to_string(),
            date: "2026-12-05".to_string(),
            from: "北京南".to_string(),
            to: "上海虹桥".to_string(),
        }]
    );

    let (status, body) = send_json(state.clone(), "POST", "/api/account/logout", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["loggedIn"], false);

    let (status, body) = send_json(state, "GET", "/api/account/trips", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["state"], "logged-out");
    assert_eq!(body["message"], "尚未登录 12306");
    assert_eq!(body["disclaimer"], ACCOUNT_TRIP_DISCLAIMER);
    assert_eq!(body["trips"].as_array().unwrap().len(), 0);
    assert!(body.get("coverage").is_none());
}

#[tokio::test]
async fn remote_peer_is_rejected_everywhere_and_meta_disables_entry() {
    skip_without_data!();
    let account = FakeAccount::new();
    let online = FakeOnline::ready(sample_online("G1"));
    let (state, _temp) = test_state("remote", account, online);
    let remote = Some(SocketAddr::from(([192, 168, 1, 20], 5000)));

    let cases = [
        ("GET", "/api/account/status", None, false),
        ("GET", "/api/account/trips", None, true),
        ("POST", "/api/account/qr", None, false),
        (
            "POST",
            "/api/account/qr/poll",
            Some(r#"{"id":"qr-id"}"#),
            false,
        ),
        ("POST", "/api/account/logout", None, false),
    ];
    for (method, uri, body, with_disclaimer) in cases {
        let (status, _, bytes) = send(state.clone(), method, uri, body, &[], remote).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{uri}");
        let body = parse_body(&bytes);
        assert_eq!(body["error"], "账号接口仅允许本机访问", "{uri}");
        if with_disclaimer {
            assert_eq!(body["disclaimer"], ACCOUNT_TRIP_DISCLAIMER);
        } else {
            assert!(body.get("disclaimer").is_none());
        }
    }

    let (status, body) = send_json(state.clone(), "GET", "/api/meta", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["capabilities"]["canAccount"], true);

    let (status, _, bytes) = send(
        state,
        "GET",
        "/api/meta",
        None,
        &[],
        Some(SocketAddr::from(([192, 168, 1, 20], 5000))),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(parse_body(&bytes)["capabilities"]["canAccount"], false);
}

#[tokio::test]
async fn qr_and_poll_guard_method_origin_and_upstream_errors() {
    skip_without_data!();
    let account = FakeAccount::new();
    let online = FakeOnline::ready(sample_online("G1"));
    let (state, _temp) = test_state("qr", account, online);

    let (status, body) = send_json(state.clone(), "GET", "/api/account/qr", None).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(body, "method not allowed\n");

    let (status, _, bytes) = send(
        state.clone(),
        "POST",
        "/api/account/qr",
        None,
        &[("sec-fetch-site", "cross-site")],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(parse_body(&bytes)["error"], "只接受同源请求");

    let (status, _, bytes) = send(
        state.clone(),
        "POST",
        "/api/account/qr",
        None,
        &[("origin", "http://evil.example")],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(parse_body(&bytes)["error"], "只接受同源请求");

    let failing = FakeAccount::new().with_qr(Err("upstream failed".to_string()));
    let (failing_state, _failing_temp) =
        test_state("qr-fail", failing, FakeOnline::ready(sample_online("G1")));
    let (status, _, bytes) = send(failing_state, "POST", "/api/account/qr", None, &[], None).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert_eq!(parse_body(&bytes)["error"], "12306 登录暂时不可用");

    let failing = FakeAccount::new().with_poll(Err("upstream failed".to_string()));
    let (failing_state, _failing_temp) =
        test_state("poll-fail", failing, FakeOnline::ready(sample_online("G1")));
    let (status, _, bytes) = send(
        failing_state,
        "POST",
        "/api/account/qr/poll",
        Some(r#"{"id":"qr-id"}"#),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert_eq!(parse_body(&bytes)["error"], "12306 扫码状态暂时不可用");
}

#[tokio::test]
async fn poll_validates_method_origin_body_and_id_limits() {
    skip_without_data!();
    let account = FakeAccount::new();
    let online = FakeOnline::ready(sample_online("G1"));
    let (state, _temp) = test_state("poll", account.clone(), online);

    let (status, body) = send_json(state.clone(), "GET", "/api/account/qr/poll", None).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(body, "method not allowed\n");

    let (status, _, bytes) = send(
        state.clone(),
        "POST",
        "/api/account/qr/poll",
        Some(r#"{"id":"qr-id"}"#),
        &[("sec-fetch-site", "same-site")],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(parse_body(&bytes)["error"], "只接受同源请求");

    for body in [
        "{",
        "{}",
        r#"{"id":""}"#,
        r#"{"id":null}"#,
        r#"{"id":false}"#,
        r#"{"id":0}"#,
        r#"{"id":[]}"#,
    ] {
        let (status, _, bytes) = send(
            state.clone(),
            "POST",
            "/api/account/qr/poll",
            Some(body),
            &[],
            None,
        )
        .await;
        let parsed = parse_body(&bytes);
        if body == "{" {
            assert_eq!(status, StatusCode::BAD_REQUEST);
            assert_eq!(parsed["error"], "请求体需要 JSON");
        } else {
            assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
            assert_eq!(parsed["error"], "id 不合法", "{body}");
        }
    }

    let long = "a".repeat(81);
    let long_body = format!(r#"{{"id":"{long}"}}"#);
    let (status, _, bytes) = send(
        state.clone(),
        "POST",
        "/api/account/qr/poll",
        Some(long_body.as_str()),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(parse_body(&bytes)["error"], "id 不合法");

    let max = "a".repeat(80);
    let max_body = format!(r#"{{"id":"{max}"}}"#);
    let (status, _) = send_json(
        state.clone(),
        "POST",
        "/api/account/qr/poll",
        Some(max_body.as_str()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let oversized = format!(r#"{{"id":"qr-id","pad":"{}"}}"#, "a".repeat(5000));
    let (status, _, bytes) = send(
        state.clone(),
        "POST",
        "/api/account/qr/poll",
        Some(oversized.as_str()),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(parse_body(&bytes)["error"], "请求体需要 JSON");

    let mut declared = Request::builder()
        .method("POST")
        .uri("/api/account/qr/poll")
        .header("content-length", "5000")
        .body(Body::from(r#"{"id":"qr-id"}"#))
        .unwrap();
    let response = app(state.clone())
        .oneshot({
            declared
                .extensions_mut()
                .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 5000))));
            declared
        })
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    // 无 content-length 时按 TS `text.length` 口径：UTF-8 字节超 4 KB 但 UTF-16 未超限可接受。
    let unicode_pad = "中".repeat(1500);
    assert!(unicode_pad.len() > 4 * 1024);
    let unicode_body = format!(r#"{{"id":"qr-id","pad":"{unicode_pad}"}}"#);
    let (status, _) = send_json(
        state,
        "POST",
        "/api/account/qr/poll",
        Some(unicode_body.as_str()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(account.poll_ids().last().unwrap(), "qr-id");
}

#[tokio::test]
async fn trips_report_login_required_upstream_failure_and_online_degrade() {
    skip_without_data!();
    let login_required = FakeAccount::new().with_trips(Err(AccountError::LoginRequired(
        "登录已过期，请重新扫码".to_string(),
    )));
    let (state, _temp) = test_state(
        "trips-login",
        login_required,
        FakeOnline::ready(sample_online("G1")),
    );
    let (status, body) = send_json(state, "GET", "/api/account/trips", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["state"], "logged-out");
    assert_eq!(body["message"], "登录已过期，请重新扫码");
    assert_eq!(body["disclaimer"], ACCOUNT_TRIP_DISCLAIMER);
    assert_eq!(body["trips"].as_array().unwrap().len(), 0);

    let failed =
        FakeAccount::new().with_trips(Err(AccountError::Failed("upstream failed".to_string())));
    let (state, _temp) = test_state("trips-fail", failed, FakeOnline::ready(sample_online("G1")));
    let (status, body) = send_json(state, "GET", "/api/account/trips", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["state"], "error");
    assert_eq!(body["message"], "读取本人行程失败，请稍后重试");
    assert_eq!(body["disclaimer"], ACCOUNT_TRIP_DISCLAIMER);
    assert_eq!(body["trips"].as_array().unwrap().len(), 0);

    let account = FakeAccount::new();
    let online = FakeOnline::failing("upstream failed");
    let (state, _temp) = test_state("trips-degrade", account, online);
    let (status, body) = send_json(state, "GET", "/api/account/trips", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["state"], "ok");
    assert_eq!(body["trips"].as_array().unwrap().len(), 1);
    assert_eq!(body["coverage"]["online"], true);
    assert_eq!(body["coverage"]["checked"], 1);
    assert_eq!(body["coverage"]["failed"], 1);
    assert_eq!(body["coverage"]["skipped"], 0);
    assert_eq!(body["warnings"].as_array().unwrap().len(), 0);
}
