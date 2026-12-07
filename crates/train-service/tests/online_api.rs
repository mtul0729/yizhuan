use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use tower::ServiceExt;

use train_core::{
    OnlineAvailability, OnlineEnhancementResult, OnlinePunctuality, OnlineQuery, SeatChangeOption,
    SeatChangeResult, SeatChangeSegment, TicketSeat,
};
use train_host::online::SeatStops;
use train_service::{AppState, OnlineRunner, ServerOptions, app};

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

struct FakeRunner {
    results: Mutex<HashMap<OnlineQuery, Result<OnlineEnhancementResult, String>>>,
    default_result: Mutex<Option<Result<OnlineEnhancementResult, String>>>,
    seat_result: Mutex<Option<Result<SeatChangeResult, String>>>,
    calls: Mutex<Vec<OnlineQuery>>,
    seat_calls: Mutex<Vec<(OnlineQuery, SeatStops)>>,
}

impl FakeRunner {
    fn ready(result: OnlineEnhancementResult) -> Arc<Self> {
        Arc::new(Self {
            results: Mutex::new(HashMap::new()),
            default_result: Mutex::new(Some(Ok(result))),
            seat_result: Mutex::new(None),
            calls: Mutex::new(Vec::new()),
            seat_calls: Mutex::new(Vec::new()),
        })
    }

    fn failing(message: &str) -> Arc<Self> {
        Arc::new(Self {
            results: Mutex::new(HashMap::new()),
            default_result: Mutex::new(Some(Err(message.to_string()))),
            seat_result: Mutex::new(Some(Err(message.to_string()))),
            calls: Mutex::new(Vec::new()),
            seat_calls: Mutex::new(Vec::new()),
        })
    }

    fn by_query(results: Vec<(OnlineQuery, Result<OnlineEnhancementResult, String>)>) -> Arc<Self> {
        Arc::new(Self {
            results: Mutex::new(results.into_iter().collect()),
            default_result: Mutex::new(None),
            seat_result: Mutex::new(None),
            calls: Mutex::new(Vec::new()),
            seat_calls: Mutex::new(Vec::new()),
        })
    }

    fn seat_ready(result: SeatChangeResult) -> Arc<Self> {
        Arc::new(Self {
            results: Mutex::new(HashMap::new()),
            default_result: Mutex::new(None),
            seat_result: Mutex::new(Some(Ok(result))),
            calls: Mutex::new(Vec::new()),
            seat_calls: Mutex::new(Vec::new()),
        })
    }

    fn calls(&self) -> Vec<OnlineQuery> {
        self.calls.lock().unwrap().clone()
    }

    fn seat_calls(&self) -> Vec<(OnlineQuery, SeatStops)> {
        self.seat_calls.lock().unwrap().clone()
    }
}

#[async_trait]
impl OnlineRunner for FakeRunner {
    async fn query(&self, query: &OnlineQuery) -> Result<OnlineEnhancementResult, String> {
        self.calls.lock().unwrap().push(query.clone());
        let mapped = self.results.lock().unwrap().remove(query);
        mapped
            .or_else(|| self.default_result.lock().unwrap().take())
            .unwrap_or_else(|| panic!("query 结果未配置：{query:?}"))
    }

    async fn seat_change(
        &self,
        query: &OnlineQuery,
        stops: SeatStops,
    ) -> Result<SeatChangeResult, String> {
        self.seat_calls.lock().unwrap().push((query.clone(), stops));
        self.seat_result.lock().unwrap().take().unwrap()
    }
}

struct SlowRunner {
    started: AtomicUsize,
}

impl SlowRunner {
    fn new() -> Self {
        Self {
            started: AtomicUsize::new(0),
        }
    }
}

#[async_trait]
impl OnlineRunner for SlowRunner {
    async fn query(&self, _query: &OnlineQuery) -> Result<OnlineEnhancementResult, String> {
        self.started.fetch_add(1, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_secs(30)).await;
        Err("上游异常".to_string())
    }

    async fn seat_change(
        &self,
        _query: &OnlineQuery,
        _stops: SeatStops,
    ) -> Result<SeatChangeResult, String> {
        panic!("seat_change 不应被调用")
    }
}

fn fixture_dir() -> PathBuf {
    train_testkit::data_dir()
        .expect("测试需要本机数据包")
        .canonicalize()
        .unwrap()
}

fn test_state(label: &str, runner: Arc<dyn OnlineRunner>) -> (Arc<AppState>, TempTree) {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "train-service-online-{label}-{}-{nonce}",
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
            .online(runner)
            .online_enabled(true)
            .build()
            .unwrap(),
    );
    (state, TempTree(root))
}

async fn send(state: Arc<AppState>, method: &str, uri: &str) -> (StatusCode, serde_json::Value) {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .body(Body::empty())
        .unwrap();
    let response = app(state).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body = if bytes.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or_else(|_| {
            serde_json::Value::String(String::from_utf8_lossy(&bytes).into_owned())
        })
    };
    (status, body)
}

async fn send_json(
    state: Arc<AppState>,
    method: &str,
    uri: &str,
    payload: &str,
) -> (StatusCode, serde_json::Value) {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .body(Body::from(payload.to_string()))
        .unwrap();
    let response = app(state).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body = if bytes.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or_else(|_| {
            serde_json::Value::String(String::from_utf8_lossy(&bytes).into_owned())
        })
    };
    (status, body)
}

fn sample_result() -> OnlineEnhancementResult {
    OnlineEnhancementResult {
        train: "G1".to_string(),
        date: "2026-12-05".to_string(),
        fetched_at: "2026-12-02T00:00:00Z".to_string(),
        availability: OnlineAvailability {
            status: "ok".to_string(),
            from: Some("北京南".to_string()),
            to: Some("上海虹桥".to_string()),
            reason: None,
            exchange: Some(false),
            items: vec![TicketSeat {
                seat: "二等座".to_string(),
                count: "有".to_string(),
                price: Some(553.0),
                discount: None,
            }],
            message: None,
        },
        punctuality: OnlinePunctuality {
            status: "on-time".to_string(),
            delay_minutes: None,
            expected_time: None,
            expected_kind: None,
            estimated: None,
            message: None,
        },
        warnings: Vec::new(),
    }
}

fn sample_result_for(train: &str) -> OnlineEnhancementResult {
    let mut result = sample_result();
    result.train = train.to_string();
    result
}

fn sample_seat_change() -> SeatChangeResult {
    let segment = |from: &str, to: &str| SeatChangeSegment {
        train: "G1".to_string(),
        date: "2026-12-05".to_string(),
        from: from.to_string(),
        to: to.to_string(),
        availability: OnlineAvailability {
            status: "ok".to_string(),
            from: Some(from.to_string()),
            to: Some(to.to_string()),
            reason: None,
            exchange: None,
            items: vec![TicketSeat {
                seat: "二等座".to_string(),
                count: "有".to_string(),
                price: Some(300.0),
                discount: None,
            }],
            message: None,
        },
    };
    SeatChangeResult {
        train: "G1".to_string(),
        date: "2026-12-05".to_string(),
        from: "北京南".to_string(),
        to: "上海虹桥".to_string(),
        fetched_at: "2026-12-02T00:00:00Z".to_string(),
        status: "ok".to_string(),
        message: None,
        options: vec![SeatChangeOption {
            change_station: "南京南".to_string(),
            segments: vec![segment("北京南", "南京南"), segment("南京南", "上海虹桥")],
            total_price: Some(600.0),
            warnings: Vec::new(),
        }],
        warnings: Vec::new(),
    }
}

#[tokio::test]
async fn online_train_returns_result_and_normalizes_query() {
    skip_without_data!();
    let runner = FakeRunner::ready(sample_result());
    let (state, _temp) = test_state("ok", runner.clone());
    let (status, body) = send(
        state,
        "GET",
        "/api/online/train?train=g1&date=2026-12-05&from=%E5%8C%97%E4%BA%AC%E5%8D%97&to=%E4%B8%8A%E6%B5%B7%E8%99%B9%E6%A1%A5",
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["train"], "G1");
    assert_eq!(body["date"], "2026-12-05");
    assert_eq!(body["fetchedAt"], "2026-12-02T00:00:00Z");
    assert_eq!(body["availability"]["status"], "ok");
    assert_eq!(body["availability"]["items"][0]["seat"], "二等座");
    assert_eq!(body["availability"]["items"][0]["price"], 553.0);
    assert!(body["punctuality"].is_object());
    assert_eq!(
        runner.calls(),
        vec![OnlineQuery {
            train: "G1".to_string(),
            date: "2026-12-05".to_string(),
            from: "北京南".to_string(),
            to: "上海虹桥".to_string(),
        }]
    );
}

#[tokio::test]
async fn online_train_validates_query_and_method() {
    skip_without_data!();
    let runner = FakeRunner::failing("不会被调用");
    let (state, _temp) = test_state("invalid", runner.clone());
    for (uri, message) in [
        (
            "/api/online/train?date=2026-12-05&from=%E5%8C%97%E4%BA%AC&to=%E4%B8%8A%E6%B5%B7",
            "train 需要形如 G1 的车次",
        ),
        (
            "/api/online/train?train=G1&date=2026-02-30&from=%E5%8C%97%E4%BA%AC&to=%E4%B8%8A%E6%B5%B7",
            "date 需要 YYYY-MM-DD",
        ),
        (
            "/api/online/train?train=G1&date=2026-12-05&to=%E4%B8%8A%E6%B5%B7",
            "from 与 to 不能为空",
        ),
        (
            "/api/online/train?train=G1&date=2026-12-05&from=%E5%8C%97%0A%E4%BA%AC&to=%E4%B8%8A%E6%B5%B7",
            "from 与 to 含非法字符",
        ),
    ] {
        let (status, body) = send(state.clone(), "GET", uri).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"], message);
    }
    let (status, _) = send(
        state,
        "POST",
        "/api/online/train?train=G1&date=2026-12-05&from=%E5%8C%97%E4%BA%AC&to=%E4%B8%8A%E6%B5%B7",
    )
    .await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert!(runner.calls().is_empty());
}

#[tokio::test]
async fn online_train_degrades_when_runner_fails() {
    skip_without_data!();
    let runner = FakeRunner::failing("上游异常");
    let (state, _temp) = test_state("degrade", runner);
    let (status, body) = send(
        state,
        "GET",
        "/api/online/train?train=G1&date=2026-12-05&from=%E5%8C%97%E4%BA%AC%E5%8D%97&to=%E4%B8%8A%E6%B5%B7%E8%99%B9%E6%A1%A5",
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["availability"]["status"], "unavailable");
    assert_eq!(body["availability"]["reason"], "error");
    assert_eq!(body["availability"]["from"], "北京南");
    assert_eq!(body["availability"]["to"], "上海虹桥");
    assert_eq!(body["availability"]["items"], serde_json::json!([]));
    assert_eq!(body["availability"]["message"], "在线增强暂时不可用");
    assert_eq!(body["punctuality"]["status"], "unavailable");
    assert_eq!(body["punctuality"]["message"], "在线增强不可用");
    assert_eq!(body["warnings"], serde_json::json!(["在线增强暂时不可用"]));
}

#[tokio::test]
async fn seat_change_reads_local_stops_and_returns_options() {
    skip_without_data!();
    let runner = FakeRunner::seat_ready(sample_seat_change());
    let (state, _temp) = test_state("seat-ok", runner.clone());
    let (status, body) = send(
        state,
        "GET",
        "/api/online/seat-change?train=g1&date=2026-12-05&from=%E5%8C%97%E4%BA%AC%E5%8D%97&to=%E4%B8%8A%E6%B5%B7%E8%99%B9%E6%A1%A5",
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "ok");
    assert_eq!(body["options"][0]["changeStation"], "南京南");
    assert_eq!(body["options"][0]["totalPrice"], 600.0);
    assert_eq!(
        body["options"][0]["segments"][0]["availability"]["items"][0]["seat"],
        "二等座"
    );
    let calls = runner.seat_calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(
        calls[0].0,
        OnlineQuery {
            train: "G1".to_string(),
            date: "2026-12-05".to_string(),
            from: "北京南".to_string(),
            to: "上海虹桥".to_string(),
        }
    );
    let SeatStops::Loaded(stops) = &calls[0].1 else {
        panic!("应从本地时刻表装载停站");
    };
    assert_eq!(stops.len(), 7);
    assert_eq!(stops[0].station, "北京南");
    assert_eq!(stops[0].day_offset, 0);
    assert_eq!(stops[6].station, "上海虹桥");
}

#[tokio::test]
async fn seat_change_validates_query_and_method() {
    skip_without_data!();
    let runner = FakeRunner::seat_ready(sample_seat_change());
    let (state, _temp) = test_state("seat-invalid", runner.clone());
    for (uri, message) in [
        (
            "/api/online/seat-change?date=2026-12-05&from=%E5%8C%97%E4%BA%AC&to=%E4%B8%8A%E6%B5%B7",
            "train 需要形如 G1 的车次",
        ),
        (
            "/api/online/seat-change?train=G1&date=2026-12-05&from=%E5%8C%97%E4%BA%AC&to=",
            "from 与 to 不能为空",
        ),
        (
            "/api/online/seat-change?train=G1&date=2026-12-05&from=%E5%8C%97%09%E4%BA%AC&to=%E4%B8%8A%E6%B5%B7",
            "from 与 to 含非法字符",
        ),
    ] {
        let (status, body) = send(state.clone(), "GET", uri).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"], message);
    }
    let (status, _) = send(
        state,
        "POST",
        "/api/online/seat-change?train=G1&date=2026-12-05&from=%E5%8C%97%E4%BA%AC&to=%E4%B8%8A%E6%B5%B7",
    )
    .await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert!(runner.seat_calls().is_empty());
}

#[tokio::test]
async fn seat_change_degrades_when_runner_fails() {
    skip_without_data!();
    let runner = FakeRunner::failing("上游异常");
    let (state, _temp) = test_state("seat-degrade", runner.clone());
    let (status, body) = send(
        state,
        "GET",
        "/api/online/seat-change?train=G1&date=2026-12-05&from=%E5%8C%97%E4%BA%AC%E5%8D%97&to=%E4%B8%8A%E6%B5%B7%E8%99%B9%E6%A1%A5",
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "unavailable");
    assert_eq!(body["message"], "车内换座查询暂时不可用");
    assert_eq!(body["options"], serde_json::json!([]));
    assert_eq!(
        body["warnings"],
        serde_json::json!(["车内换座查询暂时不可用"])
    );
    assert_eq!(runner.seat_calls().len(), 1);
}

#[tokio::test]
async fn journey_dedupes_queries_and_preserves_input_order() {
    skip_without_data!();
    let g1 = OnlineQuery {
        train: "G1".to_string(),
        date: "2026-12-05".to_string(),
        from: "北京南".to_string(),
        to: "上海虹桥".to_string(),
    };
    let g2 = OnlineQuery {
        train: "G2".to_string(),
        date: "2026-12-05".to_string(),
        from: "上海虹桥".to_string(),
        to: "杭州东".to_string(),
    };
    let runner = FakeRunner::by_query(vec![
        (g1.clone(), Ok(sample_result_for("G1"))),
        (g2.clone(), Ok(sample_result_for("G2"))),
    ]);
    let (state, _temp) = test_state("journey-ok", runner.clone());
    let payload = serde_json::json!({
        "segments": [
            {"train": "g1", "date": "2026-12-05", "from": "北京南", "to": "上海虹桥"},
            {"train": "G2", "date": "2026-12-05", "from": "上海虹桥", "to": "杭州东"},
            {"train": "G1", "date": "2026-12-05", "from": " 北京南 ", "to": "上海虹桥"},
        ]
    });
    let (status, body) =
        send_json(state, "POST", "/api/online/journey", &payload.to_string()).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["segments"].as_array().unwrap().len(), 2);
    assert_eq!(body["segments"][0]["query"]["train"], "G1");
    assert_eq!(body["segments"][0]["result"]["train"], "G1");
    assert_eq!(body["segments"][1]["query"]["train"], "G2");
    assert_eq!(body["segments"][1]["result"]["train"], "G2");
    let mut calls = runner.calls();
    calls.sort_by(|a, b| a.train.cmp(&b.train));
    assert_eq!(calls, vec![g1, g2]);
}

#[tokio::test]
async fn journey_degrades_only_the_failed_segment() {
    skip_without_data!();
    let g1 = OnlineQuery {
        train: "G1".to_string(),
        date: "2026-12-05".to_string(),
        from: "北京南".to_string(),
        to: "上海虹桥".to_string(),
    };
    let g2 = OnlineQuery {
        train: "G2".to_string(),
        date: "2026-12-05".to_string(),
        from: "上海虹桥".to_string(),
        to: "杭州东".to_string(),
    };
    let runner = FakeRunner::by_query(vec![
        (g1, Ok(sample_result_for("G1"))),
        (g2, Err("上游异常".to_string())),
    ]);
    let (state, _temp) = test_state("journey-degrade", runner);
    let payload = serde_json::json!({
        "segments": [
            {"train": "G1", "date": "2026-12-05", "from": "北京南", "to": "上海虹桥"},
            {"train": "G2", "date": "2026-12-05", "from": "上海虹桥", "to": "杭州东"},
        ]
    });
    let (status, body) =
        send_json(state, "POST", "/api/online/journey", &payload.to_string()).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["segments"][0]["result"]["availability"]["status"],
        "ok"
    );
    assert_eq!(
        body["segments"][1]["result"]["availability"]["status"],
        "unavailable"
    );
    assert_eq!(
        body["segments"][1]["result"]["availability"]["message"],
        "在线增强暂时不可用"
    );
    assert_eq!(
        body["segments"][1]["result"]["warnings"],
        serde_json::json!(["在线增强暂时不可用"])
    );
}

#[tokio::test(start_paused = true)]
async fn journey_times_out_and_fills_every_missing_segment() {
    skip_without_data!();
    let runner = Arc::new(SlowRunner::new());
    let (state, _temp) = test_state("journey-timeout", runner.clone());
    let payload = serde_json::json!({
        "segments": [
            {"train": "G1", "date": "2026-12-05", "from": "北京南", "to": "上海虹桥"},
            {"train": "G2", "date": "2026-12-05", "from": "上海虹桥", "to": "杭州东"},
        ]
    });
    let (status, body) =
        send_json(state, "POST", "/api/online/journey", &payload.to_string()).await;

    assert_eq!(status, StatusCode::OK);
    let segments = body["segments"].as_array().unwrap();
    assert_eq!(segments.len(), 2);
    assert_eq!(segments[0]["query"]["train"], "G1");
    assert_eq!(segments[1]["query"]["train"], "G2");
    for segment in segments {
        assert_eq!(segment["result"]["availability"]["status"], "unavailable");
        assert_eq!(
            segment["result"]["availability"]["message"],
            "在线批量核验超时，可稍后重试"
        );
    }
    assert_eq!(runner.started.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn journey_validates_payload_method_and_size() {
    skip_without_data!();
    let g1 = OnlineQuery {
        train: "G1".to_string(),
        date: "2026-12-05".to_string(),
        from: "北京南".to_string(),
        to: "上海虹桥".to_string(),
    };
    let runner = FakeRunner::by_query(vec![(g1, Ok(sample_result_for("G1")))]);
    let (state, _temp) = test_state("journey-invalid", runner.clone());

    let (status, _) = send_json(
        state.clone(),
        "GET",
        "/api/online/journey",
        "{\"segments\":[]}",
    )
    .await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);

    for (payload, message) in [
        ("{", "请求体需要 JSON"),
        ("[]", "请求体需要 JSON 对象"),
        ("{}", "segments 需要非空数组"),
        (
            r#"{"segments":[{"train":1,"date":"2026-12-05","from":"北京南","to":"上海虹桥"}]}"#,
            "segments[0]: train 需要字符串",
        ),
    ] {
        let (status, body) = send_json(state.clone(), "POST", "/api/online/journey", payload).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"], message);
    }

    let duplicated = serde_json::json!({
        "segments": (0..9).map(|_| serde_json::json!({
            "train": "G1", "date": "2026-12-05", "from": "北京南", "to": "上海虹桥"
        })).collect::<Vec<_>>()
    });
    let (status, body) = send_json(
        state.clone(),
        "POST",
        "/api/online/journey",
        &duplicated.to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["segments"].as_array().unwrap().len(), 1);

    let seventeen = serde_json::json!({
        "segments": (1..=17).map(|index| serde_json::json!({
            "train": format!("G{index}"),
            "date": "2026-12-05",
            "from": "北京南",
            "to": "上海虹桥"
        })).collect::<Vec<_>>()
    });
    let (status, body) = send_json(
        state.clone(),
        "POST",
        "/api/online/journey",
        &seventeen.to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "segments 最多 16 个唯一区间");

    let request = Request::builder()
        .method("POST")
        .uri("/api/online/journey")
        .header("content-length", (64 * 1024 + 1).to_string())
        .body(Body::from("{}"))
        .unwrap();
    let response = app(state.clone()).oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["error"], "请求体过大");

    let large = format!("{:?}", "x".repeat(70 * 1024));
    let (status, body) = send_json(state, "POST", "/api/online/journey", &large).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(body["error"], "请求体过大");
    assert_eq!(runner.calls().len(), 1);
}
