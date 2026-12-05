use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use tower::ServiceExt;

use train_host::snapshots::open_snapshots_db;
use train_service::{AppState, ServerOptions, app};

struct TempTree(PathBuf);

impl Drop for TempTree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn test_state(label: &str) -> (Arc<AppState>, TempTree) {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "train-service-snapshots-{label}-{}-{nonce}",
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
    let state = Arc::new(AppState::new(options).unwrap());
    (state, TempTree(root))
}

fn seed_snapshot(state: &AppState, date: &str, text: &str, trains: i64, revision: i64) {
    let path = state.options.data_dir.join("snapshots.db");
    let conn = open_snapshots_db(&path).unwrap();
    conn.execute(
        "INSERT INTO dated_snapshot
           (service_date, text, train_count, data_version, fetched_at, source, revision, content_hash)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        (
            date,
            text,
            trains,
            "v1",
            "2026-11-30T12:00:00.000Z",
            "test",
            revision,
            format!("hash-{date}"),
        ),
    )
    .unwrap();
}

fn seed_day(
    state: &AppState,
    date: &str,
    status: &str,
    trains: i64,
    fetched_at: &str,
    error: &str,
) {
    let path = state.options.data_dir.join("snapshots.db");
    let conn = open_snapshots_db(&path).unwrap();
    conn.execute(
        "INSERT OR REPLACE INTO service_day
           (service_date, status, source, data_version, train_count, fetched_at, error)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        (date, status, "test", "v1", trains, fetched_at, error),
    )
    .unwrap();
}

fn seed_job(
    state: &AppState,
    date: &str,
    job_state: &str,
    attempts: i64,
    not_before: i64,
    last_error: &str,
) {
    let path = state.options.data_dir.join("snapshots.db");
    let conn = open_snapshots_db(&path).unwrap();
    conn.execute(
        "INSERT OR REPLACE INTO refresh_job
           (kind, key, service_date, state, priority, attempts, last_error, not_before,
            created_at, started_at, finished_at)
         VALUES ('service-day', ?1, ?1, ?2, 0, ?3, ?4, ?5,
                 '2026-11-30T00:00:00.000Z', '', '')",
        (date, job_state, attempts, last_error, not_before),
    )
    .unwrap();
}

fn seed_station(state: &AppState, name: &str, telecode: &str) {
    let path = state.options.data_dir.join("snapshots.db");
    let conn = open_snapshots_db(&path).unwrap();
    conn.execute(
        "INSERT OR REPLACE INTO station_identity
           (station_name, telecode, source, updated_at)
         VALUES (?1, ?2, 'test', 1)",
        (name, telecode),
    )
    .unwrap();
}

fn seed_train_identity(
    state: &AppState,
    date: &str,
    train_code: &str,
    train_no: &str,
    revision: i64,
) {
    let path = state.options.data_dir.join("snapshots.db");
    let conn = open_snapshots_db(&path).unwrap();
    conn.execute(
        "INSERT OR REPLACE INTO train_identity
           (train_code, service_date, train_no, snapshot_revision, checked_at, source)
         VALUES (?1, ?2, ?3, ?4, 1, 'test')",
        (train_code, date, train_no, revision),
    )
    .unwrap();
}

fn seed_status(
    state: &AppState,
    date: &str,
    train_code: &str,
    status: i64,
    checked_at: i64,
    train_no: &str,
    revision: i64,
) {
    let path = state.options.data_dir.join("snapshots.db");
    let conn = open_snapshots_db(&path).unwrap();
    conn.execute(
        "INSERT OR REPLACE INTO train_service_status
           (train_code, service_date, status, checked_at, source, train_no, snapshot_revision)
         VALUES (?1, ?2, ?3, ?4, 'test', ?5, ?6)",
        (train_code, date, status, checked_at, train_no, revision),
    )
    .unwrap();
}

async fn request(state: Arc<AppState>, method: &str, uri: &str) -> (StatusCode, serde_json::Value) {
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
        serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| serde_json::Value::String(String::from_utf8_lossy(&bytes).into()))
    };
    (status, body)
}

#[tokio::test]
async fn snapshot_plan_returns_window_and_ledger_states() {
    let (state, _temp) = test_state("plan");
    seed_snapshot(&state, "2026-12-03", "正文三", 3, 1);
    seed_snapshot(&state, "2026-12-04", "正文四", 4, 1);
    seed_job(
        &state,
        "2026-12-04",
        "pending",
        2,
        9_999_999_999_999,
        "backoff",
    );
    seed_snapshot(&state, "2026-12-05", "正文五", 5, 1);
    seed_day(
        &state,
        "2026-12-05",
        "ok",
        5,
        "2099-01-01T00:00:00.000Z",
        "",
    );
    seed_day(
        &state,
        "2026-12-06",
        "upstream-error",
        0,
        "2026-01-01T00:00:00.000Z",
        "上游超时",
    );
    seed_job(&state, "2026-12-07", "failed", 3, 0, "boom");

    let (status, body) = request(state, "GET", "/api/snapshots?date=2026-12-05&days=2").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        serde_json::json!({
            "travelDate": "2026-12-05",
            "start": "2026-12-03",
            "end": "2026-12-07",
            "days": 2,
            "dates": [
                "2026-12-03",
                "2026-12-04",
                "2026-12-05",
                "2026-12-06",
                "2026-12-07",
            ],
            "entries": [
                {
                    "serviceDate": "2026-12-03",
                    "state": "stale",
                    "trainCount": 0,
                    "fetchedAt": "",
                    "attempts": 0,
                    "notBefore": 0,
                    "error": "",
                },
                {
                    "serviceDate": "2026-12-04",
                    "state": "blocked",
                    "trainCount": 0,
                    "fetchedAt": "",
                    "attempts": 2,
                    "notBefore": 9_999_999_999_999i64,
                    "error": "backoff",
                },
                {
                    "serviceDate": "2026-12-05",
                    "state": "fresh",
                    "trainCount": 5,
                    "fetchedAt": "2099-01-01T00:00:00.000Z",
                    "attempts": 0,
                    "notBefore": 0,
                    "error": "",
                },
                {
                    "serviceDate": "2026-12-06",
                    "state": "stale",
                    "trainCount": 0,
                    "fetchedAt": "2026-01-01T00:00:00.000Z",
                    "attempts": 0,
                    "notBefore": 0,
                    "error": "上游超时",
                },
                {
                    "serviceDate": "2026-12-07",
                    "state": "missing",
                    "trainCount": 0,
                    "fetchedAt": "",
                    "attempts": 3,
                    "notBefore": 0,
                    "error": "boom",
                },
            ],
        })
    );
}

#[tokio::test]
async fn snapshot_plan_validation_and_missing_db() {
    let (state, _temp) = test_state("plan-validation");
    let db = state.options.data_dir.join("snapshots.db");
    assert!(!Path::new(&db).exists());

    let (status, body) = request(state.clone(), "GET", "/api/snapshots").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["snapshots"], serde_json::json!([]));
    assert_eq!(body["days"], serde_json::json!([]));
    assert_eq!(body["jobs"], serde_json::json!([]));
    assert_eq!(body["serviceStatus"], serde_json::json!([]));
    assert_eq!(body["identity"]["stationCodes"], 0);
    assert_eq!(body["identity"]["trains"], serde_json::json!([]));
    assert!(body["generatedAt"].as_str().unwrap().ends_with('Z'));

    let (status, body) = request(state.clone(), "GET", "/api/snapshots?date=2026-02-30").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "date 需要 YYYY-MM-DD");

    let (status, body) = request(
        state.clone(),
        "GET",
        "/api/snapshots?date=2026-12-05&days=abc",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "--days 需要在 0–14 之间，收到 abc");

    let (status, _) = request(state.clone(), "POST", "/api/snapshots").await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);

    let (status, body) = request(state, "GET", "/api/snapshots?date=2026-12-05&days=1").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["start"], "2026-12-03");
    assert_eq!(body["end"], "2026-12-06");
    assert_eq!(body["entries"].as_array().unwrap().len(), 4);
    assert!(
        body["entries"]
            .as_array()
            .unwrap()
            .iter()
            .all(|entry| entry["state"] == "missing")
    );
    assert!(db.exists());
}

#[tokio::test]
async fn inventory_lists_snapshots_ledger_identity_and_coverage() {
    let (state, _temp) = test_state("inventory");
    seed_snapshot(&state, "2026-12-03", "正文三", 3, 2);
    seed_snapshot(&state, "2026-12-04", "正文四", 1, 1);
    seed_day(
        &state,
        "2026-12-03",
        "ok",
        3,
        "2026-12-03T01:00:00.000Z",
        "",
    );
    seed_day(
        &state,
        "2026-12-04",
        "upstream-error",
        0,
        "2026-12-03T02:00:00.000Z",
        "超时",
    );
    seed_job(&state, "2026-12-03", "failed", 2, 0, "boom");
    seed_station(&state, "北京南", "VNP");
    seed_station(&state, "上海虹桥", "AOH");
    seed_train_identity(&state, "2026-12-03", "G1", "G1", 2);
    seed_train_identity(&state, "2026-12-03", "G2", "G2", 2);
    seed_train_identity(&state, "2026-12-03", "G3", "", 2);
    seed_status(&state, "2026-12-03", "G1", 1, 1000, "", 2);
    seed_status(&state, "2026-12-03", "G2", 2, 2000, "X", 2);
    seed_status(&state, "2026-12-03", "G3", 0, 3000, "", 2);
    seed_status(&state, "2026-12-03", "G4", 1, 4000, "", 1);

    let (status, body) = request(state, "GET", "/api/snapshots").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        serde_json::json!({
            "generatedAt": body["generatedAt"],
            "snapshots": [
                {"serviceDate": "2026-12-03", "trainCount": 3, "revision": 2},
                {"serviceDate": "2026-12-04", "trainCount": 1, "revision": 1},
            ],
            "days": [
                {
                    "serviceDate": "2026-12-03",
                    "status": "ok",
                    "source": "test",
                    "dataVersion": "v1",
                    "trainCount": 3,
                    "fetchedAt": "2026-12-03T01:00:00.000Z",
                    "error": "",
                },
                {
                    "serviceDate": "2026-12-04",
                    "status": "upstream-error",
                    "source": "test",
                    "dataVersion": "v1",
                    "trainCount": 0,
                    "fetchedAt": "2026-12-03T02:00:00.000Z",
                    "error": "超时",
                },
            ],
            "jobs": [
                {
                    "serviceDate": "2026-12-03",
                    "state": "failed",
                    "priority": 0,
                    "attempts": 2,
                    "lastError": "boom",
                    "notBefore": 0,
                    "createdAt": "2026-11-30T00:00:00.000Z",
                    "startedAt": "",
                    "finishedAt": "",
                },
            ],
            "serviceStatus": [
                {
                    "serviceDate": "2026-12-03",
                    "total": 2,
                    "running": 1,
                    "stopped": 0,
                    "unknown": 1,
                    "latestCheckedAt": 3000,
                },
                {
                    "serviceDate": "2026-12-04",
                    "total": 0,
                    "running": 0,
                    "stopped": 0,
                    "unknown": 0,
                    "latestCheckedAt": 0,
                },
            ],
            "identity": {
                "stationCodes": 2,
                "trains": [
                    {"serviceDate": "2026-12-03", "count": 2},
                    {"serviceDate": "2026-12-04", "count": 0},
                ],
            },
        })
    );
    assert!(body["generatedAt"].as_str().unwrap().ends_with('Z'));
}

#[tokio::test]
async fn window_returns_ordered_records_and_camel_case_fields() {
    let (state, _temp) = test_state("window");
    seed_snapshot(&state, "2026-12-03", "正文三", 3, 5);
    seed_snapshot(&state, "2026-12-01", "正文一", 1, 1);
    seed_snapshot(&state, "2026-12-02", "正文二", 2, 2);
    seed_snapshot(&state, "2026-12-04", "正文四", 4, 4);

    let (status, body) = request(
        state,
        "GET",
        "/api/snapshots/window?from=2026-12-01&to=2026-12-03",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        serde_json::json!({
            "start": "2026-12-01",
            "end": "2026-12-03",
            "dates": ["2026-12-01", "2026-12-02", "2026-12-03"],
            "records": [
                {
                    "serviceDate": "2026-12-01",
                    "trainCount": 1,
                    "dataVersion": "v1",
                    "fetchedAt": "2026-11-30T12:00:00.000Z",
                    "source": "test",
                    "revision": 1,
                    "contentHash": "hash-2026-12-01",
                    "text": "正文一",
                },
                {
                    "serviceDate": "2026-12-02",
                    "trainCount": 2,
                    "dataVersion": "v1",
                    "fetchedAt": "2026-11-30T12:00:00.000Z",
                    "source": "test",
                    "revision": 2,
                    "contentHash": "hash-2026-12-02",
                    "text": "正文二",
                },
                {
                    "serviceDate": "2026-12-03",
                    "trainCount": 3,
                    "dataVersion": "v1",
                    "fetchedAt": "2026-11-30T12:00:00.000Z",
                    "source": "test",
                    "revision": 5,
                    "contentHash": "hash-2026-12-03",
                    "text": "正文三",
                },
            ],
        })
    );
}

#[tokio::test]
async fn window_date_and_days_use_typescript_window() {
    let (state, _temp) = test_state("days");
    seed_snapshot(&state, "2026-12-03", "前一天", 1, 1);
    seed_snapshot(&state, "2026-12-05", "当天", 1, 1);

    let (status, body) = request(
        state.clone(),
        "GET",
        "/api/snapshots/window?date=2026-12-05&days=2",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["start"], "2026-12-03");
    assert_eq!(body["end"], "2026-12-07");
    assert_eq!(
        body["dates"],
        serde_json::json!([
            "2026-12-03",
            "2026-12-04",
            "2026-12-05",
            "2026-12-06",
            "2026-12-07",
        ])
    );
    assert_eq!(body["records"].as_array().unwrap().len(), 2);

    let (status, body) =
        request(state, "GET", "/api/snapshots/window?date=2026-12-05&days=0").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["start"], "2026-12-03");
    assert_eq!(body["end"], "2026-12-05");
    assert_eq!(body["dates"].as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn nearest_prefers_earlier_date_on_equal_distance() {
    let (state, _temp) = test_state("nearest");
    seed_snapshot(&state, "2026-12-02", "较早", 1, 1);
    seed_snapshot(&state, "2026-12-06", "较晚", 1, 1);

    let (status, body) = request(
        state.clone(),
        "GET",
        "/api/snapshots/nearest?date=2026-12-04",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["date"], "2026-12-04");
    assert_eq!(body["record"]["serviceDate"], "2026-12-02");

    let (status, body) = request(state, "GET", "/api/snapshots/nearest?date=2026-12-06").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["record"]["serviceDate"], "2026-12-06");
}

#[tokio::test]
async fn snapshot_validation_matches_typescript_messages() {
    let (state, _temp) = test_state("validation");

    for uri in [
        "/api/snapshots/window",
        "/api/snapshots/window?date=2026-02-30",
    ] {
        let (status, body) = request(state.clone(), "GET", uri).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}");
        assert_eq!(body["error"], "date 需要 YYYY-MM-DD");
    }

    let (status, body) = request(
        state.clone(),
        "GET",
        "/api/snapshots/window?from=2026-12-01",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body["error"],
        "from / to 需要合法的 YYYY-MM-DD，且 from ≤ to"
    );

    let (status, body) = request(
        state.clone(),
        "GET",
        "/api/snapshots/window?from=2026-12-03&to=2026-12-01",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body["error"],
        "from / to 需要合法的 YYYY-MM-DD，且 from ≤ to"
    );

    for days in ["abc", "15", "1.5", "-1"] {
        let uri = format!("/api/snapshots/window?date=2026-12-05&days={days}");
        let (status, body) = request(state.clone(), "GET", &uri).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}");
        assert_eq!(
            body["error"],
            format!("--days 需要在 0–14 之间，收到 {days}")
        );
    }

    for uri in [
        "/api/snapshots/window?date=2026-12-05&days=1e1",
        "/api/snapshots/window?date=2026-12-05&days=0x2",
    ] {
        let (status, _) = request(state.clone(), "GET", uri).await;
        assert_eq!(status, StatusCode::OK, "{uri}");
    }

    for method in ["POST", "PUT"] {
        let (status, _) = request(state.clone(), method, "/api/snapshots/window").await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    }
}

#[tokio::test]
async fn missing_snapshot_db_degrades_to_empty_results() {
    let (state, _temp) = test_state("missing");
    let db = state.options.data_dir.join("snapshots.db");
    assert!(!Path::new(&db).exists());

    let (status, body) = request(
        state.clone(),
        "GET",
        "/api/snapshots/window?date=2026-12-05&days=1",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["records"], serde_json::json!([]));
    assert_eq!(body["dates"].as_array().unwrap().len(), 4);
    assert!(db.exists());

    let (status, body) = request(state, "GET", "/api/snapshots/nearest?date=2026-12-05").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        serde_json::json!({ "date": "2026-12-05", "record": null })
    );
}
