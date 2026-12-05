use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use tower::ServiceExt;

use train_core::{
    ServiceDayStatus, SnapshotPlanEntry, SnapshotPlanResult, SnapshotPlanState,
    SnapshotRefreshFailure, SnapshotSyncReport, SnapshotWindow,
};
use train_service::{AppState, AsyncSnapshotSyncRunner, ServerOptions, SnapshotSyncRequest, app};

struct TempTree(PathBuf);

impl Drop for TempTree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct FakeRunner {
    report: Mutex<Option<Result<SnapshotSyncReport, String>>>,
    calls: Mutex<Vec<SnapshotSyncRequest>>,
    gate: Option<Arc<(AtomicBool, tokio::sync::Notify)>>,
}

impl FakeRunner {
    fn ready(report: SnapshotSyncReport) -> Arc<Self> {
        Arc::new(Self {
            report: Mutex::new(Some(Ok(report))),
            calls: Mutex::new(Vec::new()),
            gate: None,
        })
    }

    fn failing(message: &str) -> Arc<Self> {
        Arc::new(Self {
            report: Mutex::new(Some(Err(message.to_string()))),
            calls: Mutex::new(Vec::new()),
            gate: None,
        })
    }

    fn gated(report: SnapshotSyncReport) -> Arc<Self> {
        Arc::new(Self {
            report: Mutex::new(Some(Ok(report))),
            calls: Mutex::new(Vec::new()),
            gate: Some(Arc::new((
                AtomicBool::new(false),
                tokio::sync::Notify::new(),
            ))),
        })
    }

    fn release(&self) {
        let Some(gate) = &self.gate else { return };
        let (open, notify) = &**gate;
        open.store(true, Ordering::SeqCst);
        notify.notify_waiters();
    }
}

#[async_trait]
impl AsyncSnapshotSyncRunner for FakeRunner {
    fn has(&self, _service_date: &str) -> bool {
        false
    }

    async fn sync(&self, request: SnapshotSyncRequest) -> Result<SnapshotSyncReport, String> {
        self.calls.lock().unwrap().push(request);
        if let Some(gate) = &self.gate {
            let (open, notify) = &**gate;
            while !open.load(Ordering::SeqCst) {
                notify.notified().await;
            }
        }
        self.report.lock().unwrap().take().unwrap()
    }
}

fn test_state(label: &str, runner: Arc<dyn AsyncSnapshotSyncRunner>) -> (Arc<AppState>, TempTree) {
    test_state_with(label, runner, true)
}

fn test_state_with(
    label: &str,
    runner: Arc<dyn AsyncSnapshotSyncRunner>,
    snapshot_write: bool,
) -> (Arc<AppState>, TempTree) {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "train-service-sync-{label}-{}-{nonce}",
        std::process::id()
    ));
    let data_dir = root.join("data");
    fs::create_dir_all(&data_dir).unwrap();
    let options = ServerOptions {
        host: "127.0.0.1".to_string(),
        port: 0,
        root: root.clone(),
        data_dir,
        cache_dir: root.join("cache"),
        backup_dir: root.join("backup"),
        settings_path: root.join("设置.ini"),
    };
    let state = Arc::new(
        AppState::builder(options)
            .snapshot(runner)
            .snapshot_write(snapshot_write)
            .build()
            .unwrap(),
    );
    (state, TempTree(root))
}

fn entry(date: &str, state: SnapshotPlanState) -> SnapshotPlanEntry {
    SnapshotPlanEntry {
        service_date: date.to_string(),
        state,
        train_count: 12,
        fetched_at: "2026-12-02T04:00:00.000Z".to_string(),
        attempts: 1,
        not_before: 0,
        error: String::new(),
    }
}

fn sample_report() -> SnapshotSyncReport {
    let entries = vec![
        entry("2026-12-03", SnapshotPlanState::Fresh),
        entry("2026-12-04", SnapshotPlanState::Missing),
    ];
    SnapshotSyncReport {
        travel_date: "2026-12-05".to_string(),
        window: SnapshotPlanResult {
            window: SnapshotWindow {
                travel_date: "2026-12-05".to_string(),
                start: "2026-12-03".to_string(),
                end: "2026-12-09".to_string(),
                days: 4,
                dates: vec![
                    "2026-12-03".to_string(),
                    "2026-12-04".to_string(),
                    "2026-12-05".to_string(),
                ],
            },
            entries: entries.clone(),
        },
        budget: 2,
        refreshed: vec!["2026-12-04".to_string()],
        failed: vec![SnapshotRefreshFailure {
            service_date: "2026-12-05".to_string(),
            status: ServiceDayStatus::UpstreamError,
            message: "上游超时".to_string(),
        }],
        skipped: vec!["2026-12-03".to_string()],
        remaining: 2,
        identities: 3,
        entries,
    }
}

async fn send(
    state: Arc<AppState>,
    method: &str,
    uri: &str,
    origin: Option<&str>,
) -> (StatusCode, serde_json::Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(origin) = origin {
        builder = builder
            .header("origin", origin)
            .header("host", "127.0.0.1:8766");
    }
    let response = app(state)
        .oneshot(builder.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body = if bytes.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| serde_json::Value::String(String::from_utf8_lossy(&bytes).into()))
    };
    (status, body)
}

#[tokio::test]
async fn sync_returns_typescript_report_shape() {
    let (state, _temp) = test_state("shape", FakeRunner::ready(sample_report()));
    let (status, body) = send(state, "POST", "/api/snapshots/sync?date=2026-12-05", None).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["travelDate"], "2026-12-05");
    assert_eq!(body["budget"], 2);
    assert_eq!(body["window"]["start"], "2026-12-03");
    assert_eq!(body["window"]["end"], "2026-12-09");
    assert_eq!(body["window"]["entries"][1]["serviceDate"], "2026-12-04");
    assert_eq!(body["window"]["entries"][1]["state"], "missing");
    assert_eq!(body["failed"][0]["status"], "upstream-error");
    assert_eq!(body["failed"][0]["serviceDate"], "2026-12-05");
    assert_eq!(body["remaining"], 2);
    assert_eq!(body["identities"], 3);
    assert_eq!(body["entries"][0]["attempts"], 1);
    assert_eq!(body["entries"].as_array().unwrap().len(), 2);
    assert_eq!(body["skipped"][0], "2026-12-03");
}

#[tokio::test]
async fn sync_validates_date_days_and_budget() {
    let (state, _temp) = test_state("validate", FakeRunner::ready(sample_report()));

    let (status, body) = send(Arc::clone(&state), "POST", "/api/snapshots/sync", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "date 需要 YYYY-MM-DD");

    let (status, body) = send(
        Arc::clone(&state),
        "POST",
        "/api/snapshots/sync?date=2026-12-05&days=15",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "--days 需要在 0–14 之间，收到 15");

    let (status, body) = send(
        Arc::clone(&state),
        "POST",
        "/api/snapshots/sync?date=2026-12-05&budget=-1",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "--budget 需要在 0–16 之间，收到 -1");

    let (status, _) = send(
        Arc::clone(&state),
        "GET",
        "/api/snapshots/sync?date=2026-12-05",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn sync_passes_force_flag_to_runner() {
    let runner = FakeRunner::ready(sample_report());
    let (state, _temp) = test_state("force-on", runner.clone());
    let (status, _) = send(
        state,
        "POST",
        "/api/snapshots/sync?date=2026-12-05&force=1",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(runner.calls.lock().unwrap()[0].force);

    let runner = FakeRunner::ready(sample_report());
    let (state, _temp) = test_state("force-off", runner.clone());
    let (status, _) = send(state, "POST", "/api/snapshots/sync?date=2026-12-05", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!runner.calls.lock().unwrap()[0].force);
}

#[tokio::test]
async fn sync_rejects_invalid_force_flag() {
    let runner = FakeRunner::ready(sample_report());
    let (state, _temp) = test_state("force-invalid", runner.clone());
    let (status, body) = send(
        state,
        "POST",
        "/api/snapshots/sync?date=2026-12-05&force=yes",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "--force 只接受 0 或 1，收到 yes");
    assert!(runner.calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn sync_rejects_cross_origin_and_maps_runner_failure() {
    let (state, _temp) = test_state("origin", FakeRunner::ready(sample_report()));
    let (status, body) = send(
        Arc::clone(&state),
        "POST",
        "/api/snapshots/sync?date=2026-12-05",
        Some("http://evil.example"),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "只接受同源请求");

    let (state, _temp) = test_state("failure", FakeRunner::failing("boom"));
    let (status, body) = send(state, "POST", "/api/snapshots/sync?date=2026-12-05", None).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body["error"], "快照同步失败：boom");
}

#[tokio::test]
async fn sync_rejects_when_snapshot_write_is_disabled() {
    let runner = FakeRunner::ready(sample_report());
    let (state, _temp) = test_state_with("disabled", runner.clone(), false);

    let (status, body) = send(
        Arc::clone(&state),
        "POST",
        "/api/snapshots/sync?date=2026-12-05",
        Some("http://evil.example"),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "只接受同源请求");

    let (status, body) = send(state, "POST", "/api/snapshots/sync?date=2026-12-05", None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "快照同步接口未启用");
    assert!(runner.calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn sync_returns_429_while_another_run_is_active() {
    let runner = FakeRunner::gated(sample_report());
    let (state, _temp) = test_state("busy", runner.clone());

    let first_state = Arc::clone(&state);
    let first = tokio::spawn(async move {
        send(
            first_state,
            "POST",
            "/api/snapshots/sync?date=2026-12-05&budget=1",
            None,
        )
        .await
    });
    for _ in 0..200 {
        if !runner.calls.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(runner.calls.lock().unwrap().len(), 1);
    assert_eq!(runner.calls.lock().unwrap()[0].budget, 1);

    let (status, body) = send(
        Arc::clone(&state),
        "POST",
        "/api/snapshots/sync?date=2026-12-05",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(body["error"], "已有同步任务在执行");

    runner.release();
    let (status, body) = first.await.unwrap();
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["budget"], 2);
}
