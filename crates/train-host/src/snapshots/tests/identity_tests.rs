use std::collections::HashMap;

use rusqlite::params;
use train_core::{
    RunStatus, ServiceStatusRecord, SnapshotWriteOptions, StagedSnapshotCommit,
    TrainIdentityRecord, TrainStopOverride, TrainStopStore, TrainStopSyncAction,
    TrainStopSyncOptions, sync_train_stops,
};

use super::super::{SqliteIdentityStore, SqliteSnapshotLedger};
use super::support::{NOW, memory_ledger, stored_text, timetable};

#[test]
fn station_index_uses_text_overrides_codes_and_cancelled_flags() {
    let date = "2026-12-05";
    let mut ledger = memory_ledger();
    ledger
        .conn
        .execute(
            "INSERT INTO station_identity
                   (station_name, telecode, source, updated_at, source_priority)
                 VALUES ('甲', 'JIA', '12306', ?1, 100)",
            params![NOW],
        )
        .unwrap();
    ledger
        .conn
        .execute(
            "INSERT INTO train_override (service_date, train_code, text)
                 VALUES (?1, 'G1', ?2)",
            params![
                date,
                "G1\n甲站\t08:10\t08:10\n乙站\t09:10\t09:10\n丁站\t10:10\t10:10"
            ],
        )
        .unwrap();
    let text = "离线数据版本：test\n开行日期：2026/12/05\n共计2趟\n\n\
                    G1\n甲站\t08:00\t08:00\n乙站\t09:00\t09:00\n丁站\t10:00\t10:00\n\n\
                    @cancelled\nG3\n甲站\t09:00\t09:00\n丙站\t11:00\t11:00\n";
    let mut staged = StagedSnapshotCommit::new(date).unwrap();
    staged
        .stage_snapshot(
            date,
            text,
            SnapshotWriteOptions {
                train_count: Some(2),
                ..SnapshotWriteOptions::default()
            },
        )
        .unwrap();
    ledger.commit_staged(&mut staged, NOW, None).unwrap();

    let mut statement = ledger
        .conn
        .prepare(
            "SELECT station_name, train_code, dep_min, cancelled, station_code
                 FROM station_departure WHERE service_date = ?1
                 ORDER BY station_name, dep_min",
        )
        .unwrap();
    let rows = statement
        .query_map(params![date], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i32>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, String>(4)?,
            ))
        })
        .unwrap()
        .collect::<Vec<_>>();
    let rows = rows.into_iter().map(Result::unwrap).collect::<Vec<_>>();
    assert_eq!(
        rows,
        vec![
            (
                "乙".to_string(),
                "G1".to_string(),
                9 * 60 + 10,
                0,
                String::new()
            ),
            (
                "甲".to_string(),
                "G1".to_string(),
                8 * 60 + 10,
                0,
                "JIA".to_string()
            ),
            (
                "甲".to_string(),
                "G3".to_string(),
                9 * 60,
                1,
                "JIA".to_string()
            ),
        ]
    );
    let text = stored_text(&ledger, date);
    assert!(text.contains("甲站\t08:00\t08:00\tJIA"));
    let index_revision: i64 = ledger
        .conn
        .query_row(
            "SELECT station_index_revision FROM dated_snapshot WHERE service_date = ?1",
            params![date],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(index_revision, 1);
}

#[test]
fn train_stop_store_writes_revisions_and_rebuilds_index() {
    let date = "2026-12-05";
    let mut ledger = memory_ledger();
    let text = timetable(date);
    ledger
        .conn
        .execute(
            "INSERT INTO dated_snapshot
                   (service_date, text, train_count, data_version, fetched_at, source,
                    revision, content_hash)
                 VALUES (?1, ?2, 1, 'v1', '', 'test', 3, '')",
            params![date, text],
        )
        .unwrap();
    ledger
        .conn
        .execute(
            "INSERT INTO train_identity
                   (train_code, service_date, train_no, checked_at)
                 VALUES ('G1', ?1, '24000000G10L', ?2)",
            params![date, NOW],
        )
        .unwrap();

    assert!(TrainStopStore::has_snapshot(&ledger, date));
    assert!(!TrainStopStore::has_snapshot(&ledger, "2026/12/05"));
    assert_eq!(
        TrainStopStore::read_train_no(&ledger, date, "g1"),
        Some("24000000G10L".to_string())
    );
    assert_eq!(
        TrainStopStore::snapshot_text(&ledger, date)
            .unwrap()
            .unwrap(),
        text
    );

    let first = "@train_no 24000000G10L\nG1\n甲站\t08:10\t08:10\n乙站\t10:10\t10:10";
    let revision = TrainStopStore::write_train_override(
        &mut ledger,
        TrainStopOverride {
            service_date: date,
            train_code: "g1",
            train_no: "24000000G10L",
            text: first.to_string(),
            source: "12306",
            source_priority: 100,
            checked_at: "2026-12-01T00:00:00Z".to_string(),
            rebuild_index: true,
        },
    )
    .unwrap();
    assert_eq!(revision, 1);
    let (stored, source, checked_at) = ledger
        .conn
        .query_row(
            "SELECT text, source, checked_at FROM train_override
                 WHERE service_date = ?1 AND train_code = 'G1'",
            params![date],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .unwrap();
    assert_eq!(stored, first);
    assert_eq!(source, "12306");
    assert_eq!(checked_at, "2026-12-01T00:00:00Z");
    let departures: Vec<(String, i32)> = ledger
        .conn
        .prepare(
            "SELECT station_name, dep_min FROM station_departure
                 WHERE service_date = ?1 ORDER BY station_name",
        )
        .unwrap()
        .query_map(params![date], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(departures, vec![("甲".to_string(), 8 * 60 + 10)]);
    let index_revision: i64 = ledger
        .conn
        .query_row(
            "SELECT station_index_revision FROM dated_snapshot WHERE service_date = ?1",
            params![date],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(index_revision, 3);

    // 相同内容只刷新核验时间，revision 不升，空来源沿用旧值。
    let same = TrainStopStore::write_train_override(
        &mut ledger,
        TrainStopOverride {
            service_date: date,
            train_code: "G1",
            train_no: "24000000G10L",
            text: format!("\r\n{first}\r\n"),
            source: "",
            source_priority: 0,
            checked_at: "2026-12-01T01:00:00Z".to_string(),
            rebuild_index: false,
        },
    )
    .unwrap();
    assert_eq!(same, 1);
    let (checked_at, source_priority): (String, i64) = ledger
        .conn
        .query_row(
            "SELECT checked_at, source_priority FROM train_override
                 WHERE service_date = ?1 AND train_code = 'G1'",
            params![date],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(checked_at, "2026-12-01T01:00:00Z");
    assert_eq!(source_priority, 100);

    let changed = first.replace("08:10", "08:20").replace("10:10", "10:20");
    let revision = TrainStopStore::write_train_override(
        &mut ledger,
        TrainStopOverride {
            service_date: date,
            train_code: "G1",
            train_no: "",
            text: changed,
            source: "manual",
            source_priority: 200,
            checked_at: "2026-12-01T02:00:00Z".to_string(),
            rebuild_index: false,
        },
    )
    .unwrap();
    assert_eq!(revision, 2);
    let train_no: String = ledger
        .conn
        .query_row(
            "SELECT train_no FROM train_override
                 WHERE service_date = ?1 AND train_code = 'G1'",
            params![date],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(train_no, "24000000G10L");
}

#[test]
fn train_stop_store_rejects_invalid_override_and_honors_defer_index() {
    let date = "2026-12-05";
    let mut ledger = memory_ledger();
    ledger
        .conn
        .execute(
            "INSERT INTO dated_snapshot
                   (service_date, text, train_count, data_version, fetched_at, source,
                    revision, content_hash)
                 VALUES (?1, ?2, 1, 'v1', '', 'test', 1, '')",
            params![date, timetable(date)],
        )
        .unwrap();

    assert!(
        TrainStopStore::write_train_override(
            &mut ledger,
            TrainStopOverride {
                service_date: "2026/12/05",
                train_code: "G1",
                train_no: "",
                text: "G1\n甲站\t08:00\t08:00".to_string(),
                source: "12306",
                source_priority: 100,
                checked_at: "2026-12-01T00:00:00Z".to_string(),
                rebuild_index: true,
            },
        )
        .is_err()
    );
    assert!(
        TrainStopStore::write_train_override(
            &mut ledger,
            TrainStopOverride {
                service_date: date,
                train_code: "G1",
                train_no: "",
                text: "G1".to_string(),
                source: "12306",
                source_priority: 100,
                checked_at: "2026-12-01T00:00:00Z".to_string(),
                rebuild_index: true,
            },
        )
        .is_err()
    );

    let text = "@train_no 24000000G10L\nG1\n甲站\t08:30\t08:30\n乙站\t10:30\t10:30";
    assert_eq!(
        TrainStopStore::write_train_override(
            &mut ledger,
            TrainStopOverride {
                service_date: date,
                train_code: "G1",
                train_no: "24000000G10L",
                text: text.to_string(),
                source: "12306",
                source_priority: 100,
                checked_at: "2026-12-01T00:00:00Z".to_string(),
                rebuild_index: false,
            },
        )
        .unwrap(),
        1
    );
    let departures: i64 = ledger
        .conn
        .query_row(
            "SELECT COUNT(*) FROM station_departure WHERE service_date = ?1",
            params![date],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(departures, 0);

    // 批量写入结束后显式重建一次，索引跟随合并后的覆盖。
    let mut ledger = memory_ledger();
    ledger
        .conn
        .execute(
            "INSERT INTO dated_snapshot
                   (service_date, text, train_count, data_version, fetched_at, source,
                    revision, content_hash)
                 VALUES (?1, ?2, 1, 'v1', '', 'test', 1, '')",
            params![date, timetable(date)],
        )
        .unwrap();
    TrainStopStore::write_train_override(
        &mut ledger,
        TrainStopOverride {
            service_date: date,
            train_code: "G1",
            train_no: "24000000G10L",
            text: text.to_string(),
            source: "12306",
            source_priority: 100,
            checked_at: "2026-12-01T00:00:00Z".to_string(),
            rebuild_index: true,
        },
    )
    .unwrap();
    let dep_min: i32 = ledger
        .conn
        .query_row(
            "SELECT dep_min FROM station_departure
                 WHERE service_date = ?1 AND station_name = '甲' AND train_code = 'G1'",
            params![date],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(dep_min, 8 * 60 + 30);
}

#[test]
fn sync_train_stops_uses_ledger_and_merges_new_override() {
    let date = "2026-12-05";
    let mut ledger = memory_ledger();
    ledger
        .conn
        .execute(
            "INSERT INTO dated_snapshot
                   (service_date, text, train_count, data_version, fetched_at, source,
                    revision, content_hash)
                 VALUES (?1, ?2, 1, 'v1', '', 'test', 1, '')",
            params![date, timetable(date)],
        )
        .unwrap();
    let result = train_core::sync_train_stops(
        &train_core::TrainStopSyncOptions {
            service_date: date,
            train_code: "g2",
            train_no: Some("24000000G20L"),
            source: "12306",
            source_priority: 100,
            now_ms: NOW,
            require_sequence: None,
            defer_index: true,
        },
        &mut ledger,
        |train_no, service_date| {
            assert_eq!(train_no, "24000000G20L");
            assert_eq!(service_date, date);
            Ok(vec![
                "甲\t08:00\t08:00".to_string(),
                "乙\t09:00\t09:00".to_string(),
                "丙\t10:00\t10:00".to_string(),
            ])
        },
    )
    .unwrap();
    assert_eq!(result.action, train_core::TrainStopSyncAction::Created);
    assert_eq!(result.revision, 1);
    let merged = TrainStopStore::snapshot_text(&ledger, date)
        .unwrap()
        .unwrap();
    assert!(merged.contains("G2\n甲\t08:00\t08:00\n乙\t09:00\t09:00\n丙\t10:00\t10:00"));
    let departures: i64 = ledger
        .conn
        .query_row(
            "SELECT COUNT(*) FROM station_departure WHERE service_date = ?1",
            params![date],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(departures, 0);
}

#[test]
fn identity_import_reenriches_stations_and_ignores_stale_revision() {
    let ledger = memory_ledger();
    ledger
            .conn
            .execute(
                "INSERT INTO dated_snapshot
                   (service_date, text, train_count, data_version, fetched_at, source,
                    revision, content_hash)
                 VALUES ('2026-12-07',
                         '离线数据版本：test\n开行日期：2026/12/07\n共计1趟\n\nG1\n北京南\t08:00\t08:00\n上海虹桥\t12:00\t12:00\n',
                         1, 'v1', '', 'test', 2, '')",
                [],
            )
            .unwrap();
    let store = SqliteIdentityStore { conn: ledger.conn };
    let stations = HashMap::from([
        ("北京南".to_string(), "VNP".to_string()),
        ("上海虹桥".to_string(), "AOH".to_string()),
        ("坏站".to_string(), "AB".to_string()),
    ]);
    assert_eq!(
        store.import_stations(&stations, "lulutong", NOW).unwrap(),
        2
    );
    let text: String = store
        .conn
        .query_row(
            "SELECT text FROM dated_snapshot WHERE service_date = '2026-12-07'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(text.contains("北京南\t08:00\t08:00\tVNP"));
    assert!(text.contains("上海虹桥\t12:00\t12:00\tAOH"));

    store
        .conn
        .execute(
            "INSERT INTO train_identity
                   (train_code, service_date, train_no, snapshot_revision, checked_at, source)
                 VALUES ('G1', '2026-12-07', '24000000G10L', 1, ?1, '12306-search')",
            params![NOW],
        )
        .unwrap();
    let codes = vec!["G1".to_string()];
    assert!(
        store
            .read_many_trains(&codes, "2026-12-07")
            .unwrap()
            .is_empty()
    );
    assert_eq!(store.train_count("2026-12-07").unwrap(), 0);

    store
        .conn
        .execute(
            "UPDATE train_identity SET snapshot_revision = 2 \
                 WHERE train_code = 'G1' AND service_date = '2026-12-07'",
            [],
        )
        .unwrap();
    let existing = store.read_many_trains(&codes, "2026-12-07").unwrap();
    assert!(existing.contains("G1"));
    assert_eq!(store.train_count("2026-12-07").unwrap(), 1);
}

#[test]
fn station_count_tracks_imported_stations() {
    let ledger = memory_ledger();
    let store = SqliteIdentityStore { conn: ledger.conn };
    assert_eq!(store.station_count().unwrap(), 0);
    let stations = HashMap::from([
        ("北京南".to_string(), "VNP".to_string()),
        ("上海虹桥".to_string(), "AOH".to_string()),
    ]);
    assert_eq!(store.import_stations(&stations, "12306", NOW).unwrap(), 2);
    assert_eq!(store.station_count().unwrap(), 2);
}

#[test]
fn identity_write_links_status_and_reenriches_in_one_transaction() {
    let ledger = memory_ledger();
    ledger
            .conn
            .execute(
                "INSERT INTO dated_snapshot
                   (service_date, text, train_count, data_version, fetched_at, source,
                    revision, content_hash)
                 VALUES ('2026-12-07',
                         '离线数据版本：test\n开行日期：2026/12/07\n共计1趟\n\nG1\n北京南\t08:00\t08:00\n',
                         1, 'v1', '', 'test', 1, '')",
                [],
            )
            .unwrap();
    ledger
        .conn
        .execute(
            "INSERT INTO train_service_status
                   (train_code, service_date, status, checked_at, snapshot_revision, train_no)
                 VALUES ('G1', '2026-12-07', 1, ?1, 1, '')",
            params![NOW],
        )
        .unwrap();
    let store = SqliteIdentityStore { conn: ledger.conn };
    let mut record =
        TrainIdentityRecord::new("G1", "2026-12-07", "24000000G10L", NOW, "12306-search");
    record.snapshot_revision = Some(1);
    store.write_trains(&[record]).unwrap();

    let train_no: String = store
        .conn
        .query_row(
            "SELECT train_no FROM train_service_status
                 WHERE train_code = 'G1' AND service_date = '2026-12-07'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(train_no, "24000000G10L");
    let text: String = store
        .conn
        .query_row(
            "SELECT text FROM dated_snapshot WHERE service_date = '2026-12-07'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(text.contains("@train_no 24000000G10L\nG1"));
    assert_eq!(store.train_count("2026-12-07").unwrap(), 1);
    assert_eq!(store.link_statuses("2026-12-07").unwrap(), 0);
}

#[test]
fn deferred_override_only_appears_after_station_index_rebuild() {
    let date = "2026-12-05";
    let mut ledger = memory_ledger();
    ledger
        .conn
        .execute(
            "INSERT INTO dated_snapshot
                   (service_date, text, train_count, data_version, fetched_at, source,
                    revision, content_hash)
                 VALUES (?1, ?2, 1, 'v1', '', 'test', 1, '')",
            params![date, timetable(date)],
        )
        .unwrap();
    let options = TrainStopSyncOptions {
        service_date: date,
        train_code: "G9",
        train_no: Some("240000G9"),
        source: "12306-station-board",
        source_priority: 100,
        now_ms: NOW,
        require_sequence: Some(("甲站", "乙站")),
        defer_index: true,
    };
    let result = sync_train_stops(&options, &mut ledger, |_, _| {
        Ok(vec![
            "甲站\t11:00\t11:00".to_string(),
            "乙站\t13:00\t13:00".to_string(),
        ])
    })
    .unwrap();
    assert_eq!(result.action, TrainStopSyncAction::Created);
    let count = |ledger: &SqliteSnapshotLedger| -> i64 {
        ledger
            .conn
            .query_row(
                "SELECT COUNT(*) FROM station_departure
                     WHERE service_date = ?1 AND train_code = 'G9'",
                params![date],
                |row| row.get(0),
            )
            .unwrap()
    };
    assert_eq!(count(&ledger), 0);
    ledger.rebuild_station_index(date).unwrap();
    // 终点站没有发车，不进入按站索引；这里只验证覆盖已能在重建后查到。
    assert_eq!(count(&ledger), 1);
}

#[test]
fn service_status_round_trips_through_identity_store() {
    let ledger = memory_ledger();
    let store = SqliteIdentityStore { conn: ledger.conn };
    let record = ServiceStatusRecord::new("G1", "2026-12-05", RunStatus::Stopped, NOW, "12306");
    store.write_statuses(&[record]).unwrap();

    let records = store
        .read_statuses(&["g1".to_string(), "G2".to_string()], "2026-12-05")
        .unwrap();
    assert_eq!(records.len(), 1);
    let record = &records["G1"];
    assert_eq!(record.status, RunStatus::Stopped);
    assert_eq!(record.checked_at, NOW);
    assert_eq!(record.source, "12306");
    assert_eq!(record.attempts, Some(0));
    assert_eq!(record.last_attempt_at, Some(NOW));
}

#[test]
fn service_status_is_invalidated_by_snapshot_revision_change() {
    let ledger = memory_ledger();
    let date = "2026-12-06";
    ledger
        .conn
        .execute(
            "INSERT INTO dated_snapshot (service_date, text, revision) VALUES (?1, '', 1)",
            params![date],
        )
        .unwrap();
    let store = SqliteIdentityStore { conn: ledger.conn };
    let record = ServiceStatusRecord::new("G1", date, RunStatus::Running, NOW, "12306");
    store.write_statuses(&[record]).unwrap();
    assert_eq!(
        store
            .read_statuses(&["G1".to_string()], date)
            .unwrap()
            .len(),
        1
    );

    store
        .conn
        .execute(
            "UPDATE dated_snapshot SET revision = 2 WHERE service_date = ?1",
            params![date],
        )
        .unwrap();
    assert!(
        store
            .read_statuses(&["G1".to_string()], date)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn service_status_is_invalidated_by_train_number_change() {
    let ledger = memory_ledger();
    let date = "2026-12-07";
    ledger
        .conn
        .execute(
            "INSERT INTO dated_snapshot (service_date, text, revision) VALUES (?1, '', 1)",
            params![date],
        )
        .unwrap();
    ledger
        .conn
        .execute(
            "INSERT INTO train_identity
                   (train_code, service_date, train_no, checked_at)
                 VALUES ('G1', ?1, 'X1', ?2)",
            params![date, NOW],
        )
        .unwrap();
    let store = SqliteIdentityStore { conn: ledger.conn };
    let record = ServiceStatusRecord::new("G1", date, RunStatus::Running, NOW, "12306");
    store.write_statuses(&[record]).unwrap();
    assert_eq!(
        store
            .read_statuses(&["G1".to_string()], date)
            .unwrap()
            .len(),
        1
    );

    store
        .conn
        .execute(
            "UPDATE train_identity SET train_no = 'X2'
              WHERE train_code = 'G1' AND service_date = ?1",
            params![date],
        )
        .unwrap();
    assert!(
        store
            .read_statuses(&["G1".to_string()], date)
            .unwrap()
            .is_empty()
    );
}
