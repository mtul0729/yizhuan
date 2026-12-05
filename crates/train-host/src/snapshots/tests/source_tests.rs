use rusqlite::params;
use train_core::SnapshotSource;

use super::super::SqliteSnapshotSource;
use super::support::memory_ledger;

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
