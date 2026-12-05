use std::path::{Path, PathBuf};

use rusqlite::{Connection, params};
use train_core::snapshot_content_hash;

use super::super::{
    SNAPSHOTS_SCHEMA_VERSION, SqliteIdentityStore, SqliteSnapshotLedger, open_snapshots_db,
};

fn temp_db_path(label: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("yizhuan-{label}-{}-{nanos}.db", std::process::id()))
}

fn remove_db(path: &Path) {
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(format!("{}-wal", path.display()));
    let _ = std::fs::remove_file(format!("{}-shm", path.display()));
}

fn create_v10_identity_db(path: &Path) {
    let conn = Connection::open(path).unwrap();
    conn.execute_batch(
        "CREATE TABLE dated_snapshot (
           service_date TEXT PRIMARY KEY,
           text TEXT NOT NULL,
           train_count INTEGER NOT NULL DEFAULT 0,
           data_version TEXT NOT NULL DEFAULT '',
           fetched_at TEXT NOT NULL DEFAULT '',
           source TEXT NOT NULL DEFAULT '',
           revision INTEGER NOT NULL DEFAULT 1,
           station_index_revision INTEGER NOT NULL DEFAULT 0
         );
         CREATE TABLE train_override (
           service_date TEXT NOT NULL,
           train_code TEXT NOT NULL,
           train_no TEXT NOT NULL DEFAULT '',
           text TEXT NOT NULL,
           source TEXT NOT NULL DEFAULT '',
           source_priority INTEGER NOT NULL DEFAULT 0,
           checked_at TEXT NOT NULL DEFAULT '',
           revision INTEGER NOT NULL DEFAULT 1,
           PRIMARY KEY (service_date, train_code)
         );
         CREATE TABLE train_identity (
           train_code TEXT NOT NULL,
           service_date TEXT NOT NULL,
           train_no TEXT NOT NULL,
           snapshot_revision INTEGER NOT NULL DEFAULT 0,
           checked_at INTEGER NOT NULL,
           source TEXT NOT NULL DEFAULT '',
           PRIMARY KEY (train_code, service_date)
         );
         CREATE TABLE station_identity (
           station_name TEXT PRIMARY KEY,
           telecode TEXT NOT NULL,
           source TEXT NOT NULL DEFAULT '',
           updated_at INTEGER NOT NULL
         );
         PRAGMA user_version = 10;",
    )
    .unwrap();
}

fn assert_v12_schema(path: &Path) {
    let conn = Connection::open(path).unwrap();
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, SNAPSHOTS_SCHEMA_VERSION);
    for table in ["train_identity", "station_identity"] {
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info(?1) WHERE name = 'source_priority'",
                params![table],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 1, "{table} 缺少 source_priority");
    }
    for table in ["train_schedule", "train_stop"] {
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                params![table],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 1, "缺少表 {table}");
    }
}

#[test]
fn snapshot_stores_migrate_v10_before_writing_identities() {
    for label in ["ledger", "identity"] {
        let path = temp_db_path(label);
        create_v10_identity_db(&path);
        if label == "ledger" {
            drop(SqliteSnapshotLedger::open(&path).unwrap());
        } else {
            drop(SqliteIdentityStore::open(&path).unwrap());
        }
        assert_v12_schema(&path);
        remove_db(&path);
    }
}

#[test]
fn open_snapshots_db_creates_v12_schema() {
    let path = temp_db_path("schema");
    let conn = open_snapshots_db(&path).unwrap();
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, SNAPSHOTS_SCHEMA_VERSION);
    let journal: String = conn
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .unwrap();
    assert_eq!(journal.to_ascii_lowercase(), "wal");
    let timeout: i64 = conn
        .query_row("PRAGMA busy_timeout", [], |row| row.get(0))
        .unwrap();
    assert_eq!(timeout, 3000);
    for table in [
        "dated_snapshot",
        "train_service_status",
        "service_day",
        "refresh_job",
        "train_identity",
        "station_identity",
        "station_departure",
        "upstream_cache",
        "train_override",
        "discovery_audit",
        "discovery_plan_effect",
        "derived_provenance",
        "derived_provenance_state",
    ] {
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                params![table],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 1, "缺少表 {table}");
    }
    drop(conn);

    let conn = open_snapshots_db(&path).unwrap();
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, SNAPSHOTS_SCHEMA_VERSION);
    drop(conn);
    remove_db(&path);
}

#[test]
fn open_snapshots_db_migrates_v1_and_backfills_revisions() {
    let path = temp_db_path("v1");
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE dated_snapshot (
                   service_date TEXT PRIMARY KEY,
                   text TEXT NOT NULL,
                   train_count INTEGER NOT NULL DEFAULT 0,
                   data_version TEXT NOT NULL DEFAULT '',
                   fetched_at TEXT NOT NULL DEFAULT '',
                   source TEXT NOT NULL DEFAULT ''
                 );
                 CREATE TABLE train_service_status (
                   train_code TEXT NOT NULL,
                   service_date TEXT NOT NULL,
                   status INTEGER NOT NULL,
                   checked_at INTEGER NOT NULL,
                   source TEXT NOT NULL DEFAULT '',
                   PRIMARY KEY (train_code, service_date)
                 );
                 INSERT INTO dated_snapshot
                   (service_date, text, train_count, data_version, fetched_at, source)
                 VALUES ('2026-12-05', 'G1' || char(10) || '北京南' || char(9) ||
                         '06:00' || char(9) || '06:05', 1, 'v1', '', 'test');
                 INSERT INTO train_service_status
                   (train_code, service_date, status, checked_at, source)
                 VALUES ('G1', '2026-12-05', 1, 1234, '12306');
                 PRAGMA user_version = 1;",
        )
        .unwrap();
    }

    let conn = open_snapshots_db(&path).unwrap();
    let (revision, content_hash): (i64, String) = conn
        .query_row(
            "SELECT revision, content_hash FROM dated_snapshot
                 WHERE service_date = '2026-12-05'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(revision, 1);
    assert_eq!(content_hash.len(), 64);
    let (snapshot_revision, last_attempt_at, source_priority): (i64, i64, i64) = conn
        .query_row(
            "SELECT snapshot_revision, last_attempt_at, source_priority
                 FROM train_service_status
                 WHERE train_code = 'G1' AND service_date = '2026-12-05'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(snapshot_revision, 1);
    assert_eq!(last_attempt_at, 1234);
    assert_eq!(source_priority, 100);
    drop(conn);
    remove_db(&path);
}

#[test]
fn open_snapshots_db_reenriches_v6_snapshot_text() {
    let path = temp_db_path("v6");
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE dated_snapshot (
                   service_date TEXT PRIMARY KEY,
                   text TEXT NOT NULL,
                   train_count INTEGER NOT NULL DEFAULT 0,
                   data_version TEXT NOT NULL DEFAULT '',
                   fetched_at TEXT NOT NULL DEFAULT '',
                   source TEXT NOT NULL DEFAULT '',
                   revision INTEGER NOT NULL DEFAULT 1,
                   content_hash TEXT NOT NULL DEFAULT '',
                   station_index_revision INTEGER NOT NULL DEFAULT 0
                 );
                 CREATE TABLE train_identity (
                   train_code TEXT NOT NULL,
                   service_date TEXT NOT NULL,
                   train_no TEXT NOT NULL,
                   snapshot_revision INTEGER NOT NULL DEFAULT 0,
                   checked_at INTEGER NOT NULL,
                   source TEXT NOT NULL DEFAULT '',
                   PRIMARY KEY (train_code, service_date)
                 );
                 CREATE TABLE station_identity (
                   station_name TEXT PRIMARY KEY,
                   telecode TEXT NOT NULL,
                   source TEXT NOT NULL DEFAULT '',
                   updated_at INTEGER NOT NULL
                 );
                 INSERT INTO train_identity
                   (train_code, service_date, train_no, snapshot_revision, checked_at, source)
                 VALUES ('G1', '2026-12-05', '240000G1', 1, 1234, '12306-prefix');
                 INSERT INTO station_identity
                   (station_name, telecode, source, updated_at)
                 VALUES ('北京南', 'VNP', 'lulutong', 1234);
                 INSERT INTO dated_snapshot
                   (service_date, text, train_count, data_version, fetched_at, source)
                 VALUES ('2026-12-05', 'G1' || char(10) || '北京南' || char(9) ||
                         '06:00' || char(9) || '06:05', 1, 'v1', '', 'test');
                 PRAGMA user_version = 5;",
        )
        .unwrap();
    }

    let conn = open_snapshots_db(&path).unwrap();
    let (text, content_hash): (String, String) = conn
        .query_row(
            "SELECT text, content_hash FROM dated_snapshot
                 WHERE service_date = '2026-12-05'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert!(text.contains("@train_no 240000G1"));
    assert!(text.contains("北京南\t06:00\t06:05\tVNP"));
    assert_eq!(content_hash, snapshot_content_hash(&text));
    let (train_priority, station_priority): (i64, i64) = conn
        .query_row(
            "SELECT
                   (SELECT source_priority FROM train_identity
                    WHERE train_code = 'G1' AND service_date = '2026-12-05'),
                   (SELECT source_priority FROM station_identity
                    WHERE station_name = '北京南')",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(train_priority, 100);
    assert_eq!(station_priority, 20);
    drop(conn);
    remove_db(&path);
}
