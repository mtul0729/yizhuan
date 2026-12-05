use rusqlite::params;
use train_core::SnapshotSource;

use super::super::SqliteSnapshotSource;
use super::support::{memory_ledger, store_schedules, timetable};

#[test]
fn snapshot_source_merges_overrides_in_window_and_nearest() {
    let date = "2026-12-05";
    let ledger = memory_ledger();
    ledger
        .conn
        .execute(
            "INSERT INTO dated_snapshot
                   (service_date, text, train_count, data_version, fetched_at, source,
                    revision, content_hash)
                 VALUES (?1, ?2, 1, 'v1', '', 'test', 1, '')",
            params![
                date,
                "离线数据版本：test\n开行日期：2026/12/05\n共计1趟\n\n\
                     G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00\n"
            ],
        )
        .unwrap();
    ledger
        .conn
        .execute(
            "INSERT INTO train_override (service_date, train_code, text)
                 VALUES (?1, 'G1', 'G1\n甲站\t08:30\t08:30\n乙站\t10:30\t10:30')",
            params![date],
        )
        .unwrap();
    let source = SqliteSnapshotSource { conn: ledger.conn };

    let records = source.read_window(date, date).unwrap();
    assert_eq!(records.len(), 1);
    assert!(records[0].text.contains("甲站\t08:30\t08:30"));
    assert!(!records[0].text.contains("甲站\t08:00\t08:00"));

    let nearest = source.nearest("2026-12-08").unwrap().unwrap();
    assert_eq!(nearest.service_date, date);
    assert!(nearest.text.contains("乙站\t10:30\t10:30"));

    assert!(
        source
            .read_window("2026-12-06", "2026-12-05")
            .unwrap()
            .is_empty()
    );
    assert!(source.nearest("2026/12/05").unwrap().is_none());
}

#[test]
fn snapshot_source_reads_structured_schedules() {
    let date = "2026-12-05";
    let ledger = memory_ledger();
    ledger
        .conn
        .execute(
            "INSERT INTO dated_snapshot
                   (service_date, text, train_count, data_version, fetched_at, source,
                    revision, content_hash)
                 VALUES (?1, '物化缓存', 1, 'v1', '', 'test', 1, '')",
            params![date],
        )
        .unwrap();
    store_schedules(&ledger, date, &timetable(date));

    let source = SqliteSnapshotSource { conn: ledger.conn };
    let records = source.read_window(date, date).unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].schedules.len(), 1);
    let schedule = &records[0].schedules[0];
    assert_eq!(schedule.train_code, "G1");
    assert_eq!(schedule.stops.len(), 2);
    assert_eq!(schedule.stops[0].station_name, "甲站");
    assert_eq!(schedule.stops[0].departure_min, 8 * 60);
    assert_eq!(schedule.stops[1].arrival_min, 10 * 60);
}

#[test]
fn nearest_reads_structured_schedules_of_the_snapshot_date() {
    let date = "2026-12-05";
    let ledger = memory_ledger();
    ledger
        .conn
        .execute(
            "INSERT INTO dated_snapshot
                   (service_date, text, train_count, data_version, fetched_at, source,
                    revision, content_hash)
                 VALUES (?1, '物化缓存', 1, 'v1', '', 'test', 1, '')",
            params![date],
        )
        .unwrap();
    store_schedules(&ledger, date, &timetable(date));

    let source = SqliteSnapshotSource { conn: ledger.conn };
    let nearest = source.nearest("2026-12-08").unwrap().unwrap();
    assert_eq!(nearest.service_date, date);
    assert_eq!(nearest.schedules.len(), 1);
    assert_eq!(nearest.schedules[0].train_code, "G1");
}
