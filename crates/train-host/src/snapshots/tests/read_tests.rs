use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::params;
use serde_json::json;

use super::super::{SnapshotReadError, WindowQuery, open_snapshots_db, read_nearest, read_window};

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn temp_dir(label: &str) -> TempDir {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path =
        std::env::temp_dir().join(format!("train-read-{label}-{}-{nonce}", std::process::id()));
    fs::create_dir_all(&path).unwrap();
    TempDir(path)
}

fn seed_snapshot(dir: &Path, date: &str, trains: i64) {
    let conn = open_snapshots_db(&dir.join("snapshots.db")).unwrap();
    conn.execute(
        "INSERT INTO dated_snapshot
           (service_date, text, train_count, data_version, fetched_at, source, revision, content_hash)
         VALUES (?1, ?2, ?3, 'v1', '2026-11-30T12:00:00.000Z', 'test', 1, ?4)",
        params![date, format!("正文-{date}"), trains, format!("hash-{date}")],
    )
    .unwrap();
}

#[test]
fn window_range_maps_dates_and_camel_case_records() {
    let temp = temp_dir("range");
    seed_snapshot(&temp.0, "2026-12-01", 1);
    seed_snapshot(&temp.0, "2026-12-03", 3);

    let view = read_window(
        &temp.0,
        WindowQuery::Range {
            from: "2026-12-01".to_string(),
            to: "2026-12-03".to_string(),
        },
    )
    .unwrap();
    let value = serde_json::to_value(&view).unwrap();
    assert_eq!(value["start"], "2026-12-01");
    assert_eq!(value["end"], "2026-12-03");
    assert_eq!(
        value["dates"],
        json!(["2026-12-01", "2026-12-02", "2026-12-03"])
    );
    assert_eq!(value["records"][0]["serviceDate"], "2026-12-01");
    assert_eq!(value["records"][0]["trainCount"], 1);
    assert_eq!(value["records"][0]["fetchedAt"], "2026-11-30T12:00:00.000Z");
    assert_eq!(value["records"][1]["contentHash"], "hash-2026-12-03");
}

#[test]
fn window_around_expands_from_two_days_before() {
    let temp = temp_dir("around");
    seed_snapshot(&temp.0, "2026-12-03", 1);
    seed_snapshot(&temp.0, "2026-12-05", 1);

    let view = read_window(
        &temp.0,
        WindowQuery::Around {
            date: "2026-12-05".to_string(),
            days: 0,
        },
    )
    .unwrap();
    let value = serde_json::to_value(&view).unwrap();
    assert_eq!(value["start"], "2026-12-03");
    assert_eq!(value["end"], "2026-12-05");
    assert_eq!(
        value["dates"],
        json!(["2026-12-03", "2026-12-04", "2026-12-05"])
    );
    assert_eq!(value["records"].as_array().unwrap().len(), 2);
}

#[test]
fn window_rejects_invalid_range_and_around_days() {
    let temp = temp_dir("invalid-window");
    let error = read_window(
        &temp.0,
        WindowQuery::Range {
            from: "2026-12-03".to_string(),
            to: "2026-12-01".to_string(),
        },
    )
    .unwrap_err();
    assert_eq!(
        error,
        SnapshotReadError::InvalidInput("from / to 需要合法的 YYYY-MM-DD，且 from ≤ to".into())
    );

    let error = read_window(
        &temp.0,
        WindowQuery::Around {
            date: "2026-12-05".to_string(),
            days: 15,
        },
    )
    .unwrap_err();
    assert_eq!(
        error,
        SnapshotReadError::InvalidInput("days 需要在 0–14 之间，收到 15".into())
    );
}

#[test]
fn nearest_returns_closest_record_and_rejects_bad_date() {
    let temp = temp_dir("nearest");
    seed_snapshot(&temp.0, "2026-12-01", 1);
    seed_snapshot(&temp.0, "2026-12-03", 3);

    let value = serde_json::to_value(read_nearest(&temp.0, "2026-12-04").unwrap()).unwrap();
    assert_eq!(value["date"], "2026-12-04");
    assert_eq!(value["record"]["serviceDate"], "2026-12-03");
    assert_eq!(value["record"]["trainCount"], 3);

    let error = read_nearest(&temp.0, "2026/12/04").unwrap_err();
    assert_eq!(
        error,
        SnapshotReadError::InvalidInput("date 需要 YYYY-MM-DD".into())
    );
}
