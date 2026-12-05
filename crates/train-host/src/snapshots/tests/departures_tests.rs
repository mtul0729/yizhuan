use rusqlite::params;

use super::super::{SqliteStationDepartureStore, StationDepartureQuery};
use super::support::{NOW, memory_ledger, store_schedules, timetable};

#[test]
fn station_query_rebuilds_index_and_joins_identity() {
    let date = "2026-12-05";
    let empty_date = "2026-12-06";
    let ledger = memory_ledger();
    ledger
        .conn
        .execute(
            "INSERT INTO dated_snapshot
                   (service_date, text, train_count, data_version, fetched_at, source,
                    revision, content_hash, station_index_revision)
                 VALUES (?1, ?2, 1, 'v1', '', 'test', 1, '', 0)",
            params![date, timetable(date)],
        )
        .unwrap();
    store_schedules(&ledger, date, &timetable(date));
    ledger
        .conn
        .execute(
            "INSERT INTO dated_snapshot
                   (service_date, text, train_count, data_version, fetched_at, source,
                    revision, content_hash, station_index_revision)
                 VALUES (?1, '正文', 0, 'v1', '', 'test', 1, '', 1)",
            params![empty_date],
        )
        .unwrap();
    ledger
        .conn
        .execute(
            "INSERT INTO station_identity (station_name, telecode, updated_at)
                 VALUES ('甲', 'JIA', ?1)",
            params![NOW],
        )
        .unwrap();
    ledger
        .conn
        .execute(
            "INSERT INTO train_identity
                   (train_code, service_date, train_no, snapshot_revision, checked_at)
                 VALUES ('G1', ?1, '24000000G10L', 1, ?2)",
            params![date, NOW],
        )
        .unwrap();

    let mut store = SqliteStationDepartureStore { conn: ledger.conn };
    let result = store.query("甲站", date, empty_date).unwrap();
    assert_eq!(result.dates, vec![date.to_string(), empty_date.to_string()]);
    assert_eq!(result.rows.len(), 1);
    assert_eq!(result.rows[0].station_name, "甲");
    assert_eq!(result.rows[0].station_code, "JIA");
    assert_eq!(result.rows[0].train_no, "24000000G10L");
    assert_eq!(result.rows[0].dep_min, 8 * 60);
    assert_eq!(
        result.rows[0].stop_seq, 0,
        "按站索引的行序必须与正文停站顺序一致"
    );
    let index_revision: i64 = store
        .conn
        .query_row(
            "SELECT station_index_revision FROM dated_snapshot WHERE service_date = ?1",
            params![date],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(index_revision, 1);
    assert_eq!(
        store.query("甲", "2026-12-07", "2026-12-06").unwrap(),
        StationDepartureQuery::default()
    );
}
