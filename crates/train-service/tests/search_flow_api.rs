use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use tower::ServiceExt;

use train_core::{
    DiscoverTransferOptions, DiscoverTransferResult, DiscoverWindowResult, SnapshotPlanResult,
    SnapshotSyncReport, SnapshotWindow, StoppedVerifier, TransferTarget,
};
use train_host::search_discovery::{AsyncQueryDiscoveryPort, QueryDiscoveryPort};
use train_host::search_run::{AsyncPendingVerifier, AsyncVerifierPort, VerificationProgress};
use train_host::snapshots::open_snapshots_db;
use train_service::{
    AppState, AsyncSnapshotSyncRunner, SearchPorts, SearchSettings, ServerOptions,
    SnapshotSyncRequest, app,
};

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

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let source = entry.path();
        let target = to.join(entry.file_name());
        if source.is_dir() {
            copy_tree(&source, &target);
        } else {
            fs::copy(&source, &target).unwrap();
        }
    }
}

fn options(label: &str) -> (ServerOptions, TempTree) {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "train-service-search-flow-{label}-{}-{nonce}",
        std::process::id()
    ));
    let data_dir = root.join("data");
    let fixture = train_testkit::data_dir().expect("测试需要本机数据包");
    copy_tree(&fixture, &data_dir);
    let options = ServerOptions {
        host: "127.0.0.1".to_string(),
        port: 0,
        root: root.clone(),
        data_dir,
        cache_dir: root.join("cache"),
        backup_dir: root.join("backup"),
        settings_path: root.join("设置.ini"),
    };
    (options, TempTree(root))
}

struct FakeRunner {
    present: Mutex<bool>,
    present_after_sync: bool,
    fail: bool,
    calls: Arc<AtomicUsize>,
}

impl FakeRunner {
    fn new(present: bool, present_after_sync: bool, fail: bool) -> (Self, Arc<AtomicUsize>) {
        let calls = Arc::new(AtomicUsize::new(0));
        (
            Self {
                present: Mutex::new(present),
                present_after_sync,
                fail,
                calls: calls.clone(),
            },
            calls,
        )
    }
}

#[async_trait]
impl AsyncSnapshotSyncRunner for FakeRunner {
    fn has(&self, _service_date: &str) -> bool {
        *self.present.lock().unwrap()
    }

    async fn sync(&self, request: SnapshotSyncRequest) -> Result<SnapshotSyncReport, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if self.fail {
            return Err("脚本化同步失败".to_string());
        }
        *self.present.lock().unwrap() = self.present_after_sync;
        Ok(SnapshotSyncReport {
            travel_date: request.travel_date.clone(),
            window: SnapshotPlanResult {
                window: SnapshotWindow {
                    travel_date: request.travel_date.clone(),
                    start: request.travel_date.clone(),
                    end: request.travel_date.clone(),
                    days: request.days,
                    dates: Vec::new(),
                },
                entries: Vec::new(),
            },
            budget: request.budget,
            refreshed: Vec::new(),
            failed: Vec::new(),
            skipped: Vec::new(),
            remaining: 0,
            identities: 0,
            entries: Vec::new(),
        })
    }
}

struct FakeDiscovery {
    remaining: usize,
    calls: Arc<AtomicUsize>,
}

impl QueryDiscoveryPort for FakeDiscovery {
    fn direct(
        &mut self,
        service_date: &str,
        from: &str,
        to: &str,
    ) -> Result<DiscoverWindowResult, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(DiscoverWindowResult {
            service_date: service_date.to_string(),
            from: from.to_string(),
            to: to.to_string(),
            reason: "测试".to_string(),
            cached: false,
            queried: 0,
            candidates: self.remaining,
            missing: self.remaining,
            remaining: self.remaining,
            attempted: 0,
            created: 0,
            updated: 0,
            unchanged: 0,
            failed: 0,
            budget_skipped: self.remaining,
            request_failed: false,
            skipped: Vec::new(),
        })
    }

    fn transfer(
        &mut self,
        _options: &DiscoverTransferOptions<'_>,
    ) -> Result<DiscoverTransferResult, String> {
        Ok(DiscoverTransferResult {
            changed: false,
            remaining: 0,
            results: Vec::new(),
        })
    }

    fn record_plan_effect(
        &mut self,
        _service_date: &str,
        _from: &str,
        _to: &str,
        _plans_before: usize,
        _plans_after: usize,
    ) -> Result<(), String> {
        Ok(())
    }
}

#[async_trait]
impl AsyncQueryDiscoveryPort for FakeDiscovery {
    async fn direct(
        &mut self,
        service_date: &str,
        from: &str,
        to: &str,
    ) -> Result<DiscoverWindowResult, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(DiscoverWindowResult {
            service_date: service_date.to_string(),
            from: from.to_string(),
            to: to.to_string(),
            reason: "测试".to_string(),
            cached: false,
            queried: 0,
            candidates: self.remaining,
            missing: self.remaining,
            remaining: self.remaining,
            attempted: 0,
            created: 0,
            updated: 0,
            unchanged: 0,
            failed: 0,
            budget_skipped: self.remaining,
            request_failed: false,
            skipped: Vec::new(),
        })
    }

    async fn transfer(
        &mut self,
        _targets: &[TransferTarget],
        _to: &str,
        _per_hub_budget: usize,
        _exclude: &[String],
    ) -> Result<DiscoverTransferResult, String> {
        Ok(DiscoverTransferResult {
            changed: false,
            remaining: 0,
            results: Vec::new(),
        })
    }

    async fn record_plan_effect(
        &mut self,
        _service_date: &str,
        _from: &str,
        _to: &str,
        _plans_before: usize,
        _plans_after: usize,
    ) -> Result<(), String> {
        Ok(())
    }
}

struct FakeVerifier {
    stopped: HashSet<String>,
}

impl StoppedVerifier for FakeVerifier {
    fn find_stopped(&mut self, codes: &[String], _service_date: &str) -> HashSet<String> {
        codes
            .iter()
            .filter(|code| self.stopped.contains(*code))
            .cloned()
            .collect()
    }

    fn find_not_running(&mut self, _codes: &[String], _service_date: &str) -> HashSet<String> {
        HashSet::new()
    }

    fn take_network_checks(&mut self) -> usize {
        1
    }
}

struct FakeAsyncVerifier {
    active: Arc<Mutex<HashSet<String>>>,
}

impl StoppedVerifier for FakeAsyncVerifier {
    fn find_stopped(&mut self, codes: &[String], _service_date: &str) -> HashSet<String> {
        let active = self.active.lock().unwrap();
        codes
            .iter()
            .filter(|code| active.contains(*code))
            .cloned()
            .collect()
    }

    fn find_not_running(&mut self, _codes: &[String], _service_date: &str) -> HashSet<String> {
        HashSet::new()
    }

    fn take_network_checks(&mut self) -> usize {
        usize::from(!self.active.lock().unwrap().is_empty())
    }
}

struct FakeAsyncPending {
    stopped: HashSet<String>,
    active: Arc<Mutex<HashSet<String>>>,
    calls: Arc<AtomicUsize>,
    done: bool,
}

#[async_trait]
impl AsyncPendingVerifier for FakeAsyncPending {
    async fn resolve_pending(&mut self) -> VerificationProgress {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if self.done {
            return VerificationProgress::default();
        }
        self.done = true;
        *self.active.lock().unwrap() = self.stopped.clone();
        VerificationProgress {
            checked: self.stopped.len(),
            resolved: self.stopped.len(),
            changed: !self.stopped.is_empty(),
            stopped_limit_reached: false,
        }
    }
}

struct FakePorts {
    discovery_remaining: usize,
    discovery_calls: Arc<AtomicUsize>,
    stopped: HashSet<String>,
    async_verify: bool,
    async_calls: Arc<AtomicUsize>,
}

impl SearchPorts for FakePorts {
    fn discovery(
        &self,
        _service_date: &str,
        _from_id: usize,
        _to_id: usize,
    ) -> Option<Box<dyn QueryDiscoveryPort + Send>> {
        Some(Box::new(FakeDiscovery {
            remaining: self.discovery_remaining,
            calls: self.discovery_calls.clone(),
        }))
    }

    fn discovery_async(
        &self,
        _service_date: &str,
        _from_id: usize,
        _to_id: usize,
    ) -> Option<Box<dyn AsyncQueryDiscoveryPort + Send>> {
        Some(Box::new(FakeDiscovery {
            remaining: self.discovery_remaining,
            calls: self.discovery_calls.clone(),
        }))
    }

    fn verifier(&self) -> Option<Box<dyn StoppedVerifier + Send>> {
        Some(Box::new(FakeVerifier {
            stopped: self.stopped.clone(),
        }))
    }

    fn verifier_async(&self) -> Option<AsyncVerifierPort> {
        if !self.async_verify {
            return None;
        }
        let active = Arc::new(Mutex::new(HashSet::new()));
        Some(AsyncVerifierPort {
            verifier: Box::new(FakeAsyncVerifier {
                active: Arc::clone(&active),
            }),
            pending: Box::new(FakeAsyncPending {
                stopped: self.stopped.clone(),
                active,
                calls: Arc::clone(&self.async_calls),
                done: false,
            }),
        })
    }
}

fn settings() -> SearchSettings {
    SearchSettings {
        discover_missing: true,
        discovery_budget: 4,
        snapshot_budget: 2,
        sync_retry_ms: 10 * 60 * 1000,
    }
}

fn seed_snapshot(state: &AppState, service_date: &str) {
    let text = fs::read_to_string(state.options.data_dir.join("列车时刻表.txt")).unwrap();
    let conn = open_snapshots_db(&state.options.data_dir.join("snapshots.db")).unwrap();
    conn.execute(
        "INSERT INTO dated_snapshot
           (service_date, text, train_count, data_version, fetched_at, source, revision, content_hash)
         VALUES (?1, ?2, 0, 'v1', '2026-11-30T12:00:00.000Z', 'test', 0, 'hash')",
        (service_date, text),
    )
    .unwrap();
}

fn build(
    label: &str,
    runner: FakeRunner,
    remaining: usize,
    stopped: &[&str],
) -> (Arc<AppState>, TempTree, Arc<AtomicUsize>) {
    let (state, temp, calls, _) = build_with_async(label, runner, remaining, stopped, false);
    (state, temp, calls)
}

fn build_with_async(
    label: &str,
    runner: FakeRunner,
    remaining: usize,
    stopped: &[&str],
    async_verify: bool,
) -> (Arc<AppState>, TempTree, Arc<AtomicUsize>, Arc<AtomicUsize>) {
    let (options, temp) = options(label);
    let calls = Arc::new(AtomicUsize::new(0));
    let async_calls = Arc::new(AtomicUsize::new(0));
    let ports = FakePorts {
        discovery_remaining: remaining,
        discovery_calls: calls.clone(),
        stopped: stopped.iter().map(|code| (*code).to_string()).collect(),
        async_verify,
        async_calls: Arc::clone(&async_calls),
    };
    let state = AppState::builder(options)
        .snapshot(Arc::new(runner))
        .search_ports(Arc::new(ports))
        .search_settings(settings())
        .online_enabled(true)
        .build()
        .unwrap();
    (Arc::new(state), temp, calls, async_calls)
}

async fn search(state: Arc<AppState>, travel_date: &str, result_limit: u32) -> serde_json::Value {
    let payload = serde_json::json!({
        "from": "北京南",
        "to": "上海虹桥",
        "options": { "resultLimit": result_limit, "minTransferMinutes": 15 },
        "mode": "normal",
        "slack": 0,
        "travelDate": travel_date,
        "profile": "desktop",
    })
    .to_string();
    let request = Request::builder()
        .method("POST")
        .uri("/api/search")
        .header("origin", "http://127.0.0.1:8766")
        .header("host", "127.0.0.1:8766")
        .header("sec-fetch-site", "same-origin")
        .body(Body::from(payload))
        .unwrap();
    let response = app(state).oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn missing_snapshot_syncs_once_and_reports_discovery_pending() {
    skip_without_data!();
    let (runner, sync_calls) = FakeRunner::new(false, true, false);
    let (state, _temp, discovery_calls) = build("sync-once", runner, 3, &[]);

    let body = search(state.clone(), "2026-12-01", 5).await;
    assert_eq!(sync_calls.load(Ordering::SeqCst), 1);
    assert_eq!(discovery_calls.load(Ordering::SeqCst), 1);
    assert!(
        body["discoveryNotice"].as_str().unwrap().contains('3'),
        "{body}"
    );

    let body = search(state, "2026-12-01", 5).await;
    assert_eq!(sync_calls.load(Ordering::SeqCst), 1);
    assert_eq!(discovery_calls.load(Ordering::SeqCst), 2);
    assert!(
        body["discoveryNotice"].as_str().unwrap().contains('3'),
        "{body}"
    );
}

#[tokio::test]
async fn failed_sync_skips_direct_discovery_and_backs_off() {
    skip_without_data!();
    let (runner, sync_calls) = FakeRunner::new(false, false, true);
    let (state, _temp, discovery_calls) = build("sync-fail", runner, 3, &[]);

    let body = search(state.clone(), "2026-12-01", 5).await;
    assert_eq!(sync_calls.load(Ordering::SeqCst), 1);
    assert_eq!(discovery_calls.load(Ordering::SeqCst), 0);
    assert!(
        body["staleNotice"]
            .as_str()
            .unwrap()
            .contains("自动补全 2026-12-01 的时刻表未成功。"),
        "{body}"
    );
    assert_eq!(body["discoveryNotice"], "");

    let body = search(state, "2026-12-01", 5).await;
    assert_eq!(sync_calls.load(Ordering::SeqCst), 1);
    assert_eq!(discovery_calls.load(Ordering::SeqCst), 0);
    assert!(
        body["staleNotice"]
            .as_str()
            .unwrap()
            .contains("自动补全 2026-12-01 的时刻表未成功。"),
        "{body}"
    );
}

#[tokio::test]
async fn dated_snapshot_is_used_as_window_data() {
    skip_without_data!();
    let (runner, _) = FakeRunner::new(true, true, false);
    let (state, _temp, _) = build("window", runner, 0, &[]);
    seed_snapshot(&state, "2026-12-01");

    let body = search(state, "2026-12-01", 5).await;
    assert_eq!(body["dataAsOf"], "2026-12-01");
    assert_eq!(body["travelDate"], "2026-12-01");
    assert_eq!(body["journeys"].as_array().unwrap().len(), 5);
}

#[tokio::test]
async fn future_travel_date_falls_back_and_reports_both_dates() {
    skip_without_data!();
    let (runner, _) = FakeRunner::new(true, true, false);
    let (state, _temp, _) = build("future-fallback", runner, 0, &[]);

    let body = search(state, "2026-12-05", 5).await;
    assert_eq!(body["dataAsOf"], "2026-11-26");
    assert_eq!(body["travelDate"], "2026-12-05");
    assert!(!body["journeys"].as_array().unwrap().is_empty(), "{body}");
    let notice = body["staleNotice"].as_str().unwrap();
    assert!(notice.contains("2026-12-05"), "{body}");
    assert!(notice.contains("2026-11-26"), "{body}");
}

#[tokio::test]
async fn network_verifier_removes_stopped_train() {
    skip_without_data!();
    let (runner, _) = FakeRunner::new(true, true, false);
    let (state, _temp, _) = build("verifier", runner, 0, &["G25"]);
    seed_snapshot(&state, "2026-12-01");

    let body = search(state, "2026-12-01", 1).await;
    let codes = body["journeys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|journey| journey["legs"][0]["code"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(codes.len(), 1);
    assert!(!codes.contains(&"G25"), "{body}");
    assert!(
        body["stats"]
            .as_str()
            .unwrap()
            .contains("已按 12306 开行日历剔除停运/未确认车 1 趟"),
        "{body}"
    );
    assert_eq!(body["networkNotice"], "");
}

#[tokio::test]
async fn async_verifier_is_awaited_and_reruns_search() {
    skip_without_data!();
    let (runner, _) = FakeRunner::new(true, true, false);
    let (state, _temp, _, async_calls) =
        build_with_async("async-verifier", runner, 0, &["G25"], true);
    seed_snapshot(&state, "2026-12-01");

    let body = search(state, "2026-12-01", 1).await;
    assert_eq!(async_calls.load(Ordering::SeqCst), 2);
    let codes = body["journeys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|journey| journey["legs"][0]["code"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(codes.len(), 1);
    assert!(!codes.contains(&"G25"), "{body}");
    assert!(
        body["stats"]
            .as_str()
            .unwrap()
            .contains("已按 12306 开行日历剔除停运/未确认车 1 趟"),
        "{body}"
    );
}
