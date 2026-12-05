use std::collections::HashMap;

use rusqlite::{Connection, params};
use train_core::{
    RunStatus, ServiceDayRow, ServiceDayStatus, ServiceStatusRecord, SnapshotWriteOptions,
    StagedSnapshotCommit, TrainIdentityRecord, parse_snapshot_schedules,
};

use super::super::SqliteSnapshotLedger;
use super::super::shared::{iso_at, replace_schedules_on};

pub(super) const NOW: i64 = 1_798_761_600_000; // 2026-12-01T00:00:00Z

pub(super) fn memory_ledger() -> SqliteSnapshotLedger {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE dated_snapshot (
               service_date TEXT PRIMARY KEY,
               text TEXT NOT NULL,
               train_count INTEGER NOT NULL DEFAULT 0,
               data_version TEXT NOT NULL DEFAULT '',
               fetched_at TEXT NOT NULL DEFAULT '',
               source TEXT NOT NULL DEFAULT '',
               revision INTEGER NOT NULL DEFAULT 0,
               content_hash TEXT NOT NULL DEFAULT '',
               station_index_revision INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE service_day (
               service_date TEXT PRIMARY KEY,
               status TEXT NOT NULL,
               source TEXT NOT NULL DEFAULT '',
               data_version TEXT NOT NULL DEFAULT '',
               train_count INTEGER NOT NULL DEFAULT 0,
               fetched_at TEXT NOT NULL DEFAULT '',
               error TEXT NOT NULL DEFAULT ''
             );
             CREATE TABLE refresh_job (
               kind TEXT NOT NULL,
               key TEXT NOT NULL,
               service_date TEXT NOT NULL,
               state TEXT NOT NULL,
               priority INTEGER NOT NULL DEFAULT 0,
               attempts INTEGER NOT NULL DEFAULT 0,
               last_error TEXT NOT NULL DEFAULT '',
               not_before INTEGER NOT NULL DEFAULT 0,
               created_at TEXT NOT NULL,
               started_at TEXT NOT NULL DEFAULT '',
               finished_at TEXT NOT NULL DEFAULT '',
               PRIMARY KEY (kind, key)
             );
             CREATE TABLE station_departure (
               service_date TEXT NOT NULL,
               station_name TEXT NOT NULL,
               station_code TEXT NOT NULL DEFAULT '',
               train_code TEXT NOT NULL,
               dep_min INTEGER NOT NULL,
               stop_seq INTEGER NOT NULL DEFAULT 0,
               cancelled INTEGER NOT NULL DEFAULT 0,
               PRIMARY KEY (service_date, station_name, train_code, stop_seq)
             );
             CREATE TABLE train_schedule (
               service_date TEXT NOT NULL,
               train_code TEXT NOT NULL,
               train_no TEXT NOT NULL DEFAULT '',
               cancelled INTEGER NOT NULL DEFAULT 0,
               data_version TEXT NOT NULL DEFAULT '',
               source TEXT NOT NULL DEFAULT '',
               source_priority INTEGER NOT NULL DEFAULT 0,
               revision INTEGER NOT NULL DEFAULT 0,
               PRIMARY KEY (service_date, train_code)
             );
             CREATE TABLE train_stop (
               service_date TEXT NOT NULL,
               train_code TEXT NOT NULL,
               stop_sequence INTEGER NOT NULL,
               station_name TEXT NOT NULL,
               station_code TEXT NOT NULL DEFAULT '',
               arrival_minutes INTEGER NOT NULL,
               departure_minutes INTEGER NOT NULL,
               PRIMARY KEY (service_date, train_code, stop_sequence)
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
             CREATE TABLE train_service_status (
               train_code TEXT NOT NULL,
               service_date TEXT NOT NULL,
               status INTEGER NOT NULL,
               checked_at INTEGER NOT NULL,
               source TEXT NOT NULL DEFAULT '',
               snapshot_revision INTEGER NOT NULL DEFAULT 0,
               attempts INTEGER NOT NULL DEFAULT 0,
               last_attempt_at INTEGER NOT NULL DEFAULT 0,
               train_no TEXT NOT NULL DEFAULT '',
               source_priority INTEGER NOT NULL DEFAULT 0,
               PRIMARY KEY (train_code, service_date)
             );
             CREATE TABLE train_identity (
               train_code TEXT NOT NULL,
               service_date TEXT NOT NULL,
               train_no TEXT NOT NULL,
               snapshot_revision INTEGER NOT NULL DEFAULT 0,
               checked_at INTEGER NOT NULL,
               source TEXT NOT NULL DEFAULT '',
               source_priority INTEGER NOT NULL DEFAULT 0,
               PRIMARY KEY (train_code, service_date)
             );
             CREATE TABLE station_identity (
               station_name TEXT PRIMARY KEY,
               telecode TEXT NOT NULL,
               source TEXT NOT NULL DEFAULT '',
               updated_at INTEGER NOT NULL,
               source_priority INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE discovery_audit (
               service_date TEXT NOT NULL,
               from_station TEXT NOT NULL,
               to_station TEXT NOT NULL,
               source TEXT NOT NULL,
               runs INTEGER NOT NULL DEFAULT 0,
               cached_runs INTEGER NOT NULL DEFAULT 0,
               queried INTEGER NOT NULL DEFAULT 0,
               candidates INTEGER NOT NULL DEFAULT 0,
               missing INTEGER NOT NULL DEFAULT 0,
               attempted INTEGER NOT NULL DEFAULT 0,
               created INTEGER NOT NULL DEFAULT 0,
               updated INTEGER NOT NULL DEFAULT 0,
               unchanged INTEGER NOT NULL DEFAULT 0,
               skipped INTEGER NOT NULL DEFAULT 0,
               skip_no_train_no INTEGER NOT NULL DEFAULT 0,
               skip_not_in_sequence INTEGER NOT NULL DEFAULT 0,
               skip_sparse_stops INTEGER NOT NULL DEFAULT 0,
               skip_other INTEGER NOT NULL DEFAULT 0,
               failed INTEGER NOT NULL DEFAULT 0,
               request_failures INTEGER NOT NULL DEFAULT 0,
               budget_skipped INTEGER NOT NULL DEFAULT 0,
               last_remaining INTEGER NOT NULL DEFAULT 0,
               last_at TEXT NOT NULL DEFAULT '',
               PRIMARY KEY (service_date, from_station, to_station, source)
             );
             CREATE TABLE discovery_plan_effect (
               service_date TEXT NOT NULL,
               from_station TEXT NOT NULL,
               to_station TEXT NOT NULL,
               runs INTEGER NOT NULL DEFAULT 0,
               plans_before INTEGER NOT NULL DEFAULT 0,
               plans_after INTEGER NOT NULL DEFAULT 0,
               plans_added INTEGER NOT NULL DEFAULT 0,
               improved_runs INTEGER NOT NULL DEFAULT 0,
               unchanged_runs INTEGER NOT NULL DEFAULT 0,
               last_at TEXT NOT NULL DEFAULT '',
               PRIMARY KEY (service_date, from_station, to_station)
             );
             CREATE TABLE upstream_cache (
               namespace TEXT NOT NULL,
               key TEXT NOT NULL,
               value TEXT NOT NULL,
               fetched_at INTEGER NOT NULL,
               expires_at INTEGER NOT NULL,
               PRIMARY KEY (namespace, key)
             );",
    )
    .unwrap();
    SqliteSnapshotLedger { conn }
}

pub(super) fn add_snapshot(ledger: &SqliteSnapshotLedger, service_date: &str, train_count: i64) {
    ledger
        .conn
        .execute(
            "INSERT INTO dated_snapshot
                   (service_date, text, train_count, data_version, fetched_at, source,
                    revision, content_hash)
                 VALUES (?1, '正文', ?2, 'v1', '', 'test', 1, '')",
            params![service_date, train_count],
        )
        .unwrap();
}

pub(super) fn store_schedules(ledger: &SqliteSnapshotLedger, service_date: &str, text: &str) {
    let schedules = parse_snapshot_schedules(service_date, text, &HashMap::new());
    replace_schedules_on(&ledger.conn, service_date, &schedules, "v1", "test", 1).unwrap();
}

pub(super) fn day_row(service_date: &str, status: ServiceDayStatus) -> ServiceDayRow {
    ServiceDayRow {
        service_date: service_date.to_string(),
        status,
        source: "test".to_string(),
        data_version: "v1".to_string(),
        train_count: 3,
        fetched_at: iso_at(NOW - 60_000).unwrap(),
        error: String::new(),
    }
}

pub(super) fn add_aux_rows(ledger: &SqliteSnapshotLedger, service_date: &str) {
    ledger
        .conn
        .execute(
            "INSERT INTO station_departure
                   (service_date, station_name, train_code, dep_min)
                 VALUES (?1, '北京南', 'G1', 480)",
            params![service_date],
        )
        .unwrap();
    ledger
        .conn
        .execute(
            "INSERT INTO train_override (service_date, train_code, text)
                 VALUES (?1, 'G1', 'G1\n北京南\t08:00\t08:00')",
            params![service_date],
        )
        .unwrap();
    ledger
        .conn
        .execute(
            "INSERT INTO train_identity
                   (train_code, service_date, train_no, checked_at)
                 VALUES ('G1', ?1, '24000000G10L', ?2)",
            params![service_date, NOW],
        )
        .unwrap();
}

pub(super) fn timetable(service_date: &str) -> String {
    format!(
        "离线数据版本：test\n开行日期：{}\n共计1趟\n\n\
             G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00\n",
        service_date.replace('-', "/")
    )
}

pub(super) fn running_ledger(service_date: &str) -> SqliteSnapshotLedger {
    let mut ledger = memory_ledger();
    assert!(ledger.enqueue(service_date, 100, NOW).unwrap());
    assert_eq!(ledger.claim_due(1, NOW).unwrap().len(), 1);
    ledger
}

pub(super) fn stage_all(staged: &mut StagedSnapshotCommit, service_date: &str) {
    staged
        .stage_snapshot(
            service_date,
            &timetable(service_date),
            SnapshotWriteOptions {
                train_count: Some(1),
                data_version: Some("test".to_string()),
                source: Some("lulutong".to_string()),
                ..SnapshotWriteOptions::default()
            },
        )
        .unwrap();
    staged.stage_identity(TrainIdentityRecord::new(
        "G1",
        service_date,
        "24000000G10L",
        NOW,
        "12306-station-board",
    ));
    let mut status = ServiceStatusRecord::new("G1", service_date, RunStatus::Running, NOW, "12306");
    // 暂存阶段拿到的版本与车次号不可信，提交时必须按落库状态回填。
    status.snapshot_revision = Some(0);
    status.train_no = Some("暂存占位".to_string());
    staged.stage_status(status).unwrap();
}

pub(super) fn stored_text(ledger: &SqliteSnapshotLedger, service_date: &str) -> String {
    ledger
        .conn
        .query_row(
            "SELECT text FROM dated_snapshot WHERE service_date = ?1",
            params![service_date],
            |row| row.get(0),
        )
        .unwrap()
}
