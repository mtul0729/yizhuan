use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use http_body_util::BodyExt;
use tower::ServiceExt;

use train_core::{UpdateFailure, UpdateOutcome};
use train_service::{AppState, ServerOptions, UpdateReport, UpdateRequest, UpdateRunner, app};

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
    report: Mutex<Option<Result<UpdateReport, String>>>,
    calls: Mutex<Vec<UpdateRequest>>,
}

impl FakeRunner {
    fn ready(report: UpdateReport) -> Arc<Self> {
        Arc::new(Self {
            report: Mutex::new(Some(Ok(report))),
            calls: Mutex::new(Vec::new()),
        })
    }

    fn failing(message: &str) -> Arc<Self> {
        Arc::new(Self {
            report: Mutex::new(Some(Err(message.to_string()))),
            calls: Mutex::new(Vec::new()),
        })
    }

    fn calls(&self) -> Vec<UpdateRequest> {
        self.calls.lock().unwrap().clone()
    }
}

#[async_trait]
impl UpdateRunner for FakeRunner {
    async fn update(&self, request: &UpdateRequest) -> Result<UpdateReport, String> {
        self.calls.lock().unwrap().push(request.clone());
        self.report.lock().unwrap().take().unwrap()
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
    data_dir: PathBuf,
    runner: Arc<dyn UpdateRunner>,
) -> (Arc<AppState>, TempTree) {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "train-service-update-{label}-{}-{nonce}",
        std::process::id()
    ));
    let options = ServerOptions {
        host: "127.0.0.1".to_string(),
        port: 0,
        root: root.clone(),
        data_dir,
        cache_dir: root.join("cache"),
        backup_dir: root.join("backup"),
        settings_path: root.join("设置.ini"),
    };
    let state = Arc::new(AppState::builder(options).update(runner).build().unwrap());
    (state, TempTree(root))
}

async fn send(
    state: Arc<AppState>,
    method: &str,
    body: Option<&str>,
    origin: Option<&str>,
) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut builder = Request::builder().method(method).uri("/api/update");
    if let Some(origin) = origin {
        builder = builder
            .header("origin", origin)
            .header("host", "127.0.0.1:8766");
    }
    let request = builder
        .body(body.map_or_else(Body::empty, |text| Body::from(text.to_string())))
        .unwrap();
    let response = app(state).oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, headers, bytes.to_vec())
}

fn parse_body(bytes: &[u8]) -> serde_json::Value {
    if bytes.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_slice(bytes)
            .unwrap_or_else(|_| serde_json::Value::String(String::from_utf8_lossy(bytes).into()))
    }
}

fn successful_outcome() -> UpdateOutcome {
    let mut outcome = UpdateOutcome::ok("2026-12-02", 12, "20261205");
    outcome.message = "更新完成".to_string();
    outcome.station_count = 9;
    outcome.new_stations = 2;
    outcome.temp_trains = 1;
    outcome.service_date = "2026/12/02".to_string();
    outcome.snapshot_date = "2026-12-02".to_string();
    outcome
}

#[tokio::test]
async fn update_validates_method_origin_and_payload() {
    skip_without_data!();
    let runner = FakeRunner::ready(UpdateReport {
        outcome: successful_outcome(),
        logs: Vec::new(),
    });
    let (state, _root) = test_state("validation", fixture_dir(), runner);

    let (status, _, bytes) = send(state.clone(), "GET", None, None).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(parse_body(&bytes), "method not allowed\n");

    let (status, _, bytes) = send(
        state.clone(),
        "POST",
        Some(r#"{"serviceDate":"2026-12-02"}"#),
        Some("http://evil.test"),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(parse_body(&bytes)["error"], "只接受同源请求");

    for body in ["{", r#"[]"#, "{}", r#"{"serviceDate":"2026-13-01"}"#] {
        let (status, _, bytes) = send(state.clone(), "POST", Some(body), None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert!(parse_body(&bytes)["error"].as_str().is_some(), "{body}");
    }

    let oversized = format!(
        r#"{{"serviceDate":"2026-12-02","padding":"{}"}}"#,
        "x".repeat(256 * 1024)
    );
    let (status, _, bytes) = send(state, "POST", Some(&oversized), None).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(parse_body(&bytes)["error"], "请求体过大");
}

#[tokio::test]
async fn update_returns_outcome_and_logs_with_request_flags() {
    skip_without_data!();
    let runner = FakeRunner::ready(UpdateReport {
        outcome: successful_outcome(),
        logs: vec!["远端数据版本：20261205".to_string(), "更新完成".to_string()],
    });
    let (state, _root) = test_state("success", fixture_dir(), runner.clone());

    let (status, _, bytes) = send(
        state,
        "POST",
        Some(r#"{"serviceDate":"2026-12-02","includeTemp":true,"addStations":true}"#),
        None,
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    let body = parse_body(&bytes);
    assert_eq!(body["success"], true);
    assert_eq!(body["message"], "更新完成");
    assert_eq!(body["trainCount"], 12);
    assert_eq!(body["stationCount"], 9);
    assert_eq!(body["newStations"], 2);
    assert_eq!(body["tempTrains"], 1);
    assert_eq!(body["version"], "20261205");
    assert_eq!(body["serviceDate"], "2026/12/02");
    assert_eq!(body["snapshotDate"], "2026-12-02");
    assert_eq!(body["logs"][0], "远端数据版本：20261205");
    assert!(body.get("failure").is_none());

    let calls = runner.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].service_date, "2026-12-02");
    assert!(calls[0].include_temp);
    assert!(calls[0].add_stations);
}

#[tokio::test]
async fn update_maps_failures_and_runner_errors() {
    skip_without_data!();
    let failed =
        UpdateOutcome::failed("2026-12-02", UpdateFailure::NoService, "没有匹配到任何车次");
    let runner = FakeRunner::ready(UpdateReport {
        outcome: failed,
        logs: vec!["没有匹配到任何车次".to_string()],
    });
    let (state, _root) = test_state("failure", fixture_dir(), runner);
    let (status, _, bytes) =
        send(state, "POST", Some(r#"{"serviceDate":"2026-12-02"}"#), None).await;
    assert_eq!(status, StatusCode::OK);
    let body = parse_body(&bytes);
    assert_eq!(body["success"], false);
    assert_eq!(body["failure"], "no-service");
    assert_eq!(body["serviceDate"], "");
    assert!(body.get("snapshotDate").is_none());
    assert_eq!(body["logs"][0], "没有匹配到任何车次");

    let (state, _root) = test_state("runner-error", fixture_dir(), FakeRunner::failing("boom"));
    let (status, _, bytes) =
        send(state, "POST", Some(r#"{"serviceDate":"2026-12-02"}"#), None).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(parse_body(&bytes)["error"], "boom");
}

#[tokio::test]
async fn update_fails_when_reload_fails_and_flags_require_true() {
    skip_without_data!();
    let empty = TempTree(std::env::temp_dir().join(format!(
        "train-service-update-empty-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    )));
    fs::create_dir_all(&empty.0).unwrap();
    let runner = FakeRunner::ready(UpdateReport {
        outcome: successful_outcome(),
        logs: Vec::new(),
    });
    let (state, _root) = test_state("reload", empty.0.clone(), runner);
    let (status, _, bytes) =
        send(state, "POST", Some(r#"{"serviceDate":"2026-12-02"}"#), None).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(parse_body(&bytes)["error"].as_str().is_some());

    let runner = FakeRunner::ready(UpdateReport {
        outcome: successful_outcome(),
        logs: Vec::new(),
    });
    let (state, _root) = test_state("flags", fixture_dir(), runner.clone());
    let (status, _, _) = send(
        state,
        "POST",
        Some(r#"{"serviceDate":"2026-12-02","includeTemp":1,"addStations":"true"}"#),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let calls = runner.calls();
    assert!(!calls[0].include_temp);
    assert!(!calls[0].add_stations);
}
