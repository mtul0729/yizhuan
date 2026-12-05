use rusqlite::params;
use train_core::{
    DiscoverCandidate, DiscoveryAuditDelta, DiscoveryCache, DiscoveryPlanEffectDelta,
    DiscoveryStatsSink,
};

use super::super::{DiscoveryStatsFilter, SqliteDiscoveryStatsStore, SqliteJsonCache};
use super::support::{NOW, memory_ledger};

#[test]
fn discovery_stats_reads_audit_and_plan_effect_filters() {
    let ledger = memory_ledger();
    ledger
        .conn
        .execute(
            "INSERT INTO discovery_audit (
                   service_date, from_station, to_station, source, runs, cached_runs,
                   attempted, created, updated, skipped, skip_no_train_no,
                   request_failures, last_at
                 ) VALUES ('2026-12-05', '北京南', '上海虹桥', '12306-station-board',
                           3, 1, 4, 2, 1, 1, 1, 0, '2026-12-01T00:00:00.000Z')",
            [],
        )
        .unwrap();
    ledger
        .conn
        .execute(
            "INSERT INTO discovery_audit (
                   service_date, from_station, to_station, source, runs, attempted, skipped
                 ) VALUES ('2026-12-06', '北京南', '武汉', '12306-station-board', 1, 1, 0)",
            [],
        )
        .unwrap();
    ledger
        .conn
        .execute(
            "INSERT INTO discovery_plan_effect (
                   service_date, from_station, to_station, runs, plans_before,
                   plans_after, plans_added, improved_runs, unchanged_runs, last_at
                 ) VALUES ('2026-12-05', '北京南', '上海虹桥',
                           2, 10, 13, 3, 1, 1, '2026-12-01T00:00:00.000Z')",
            [],
        )
        .unwrap();

    let store = SqliteDiscoveryStatsStore { conn: ledger.conn };
    let filter = DiscoveryStatsFilter {
        from: Some("2026-12-05".to_string()),
        to: Some("2026-12-05".to_string()),
        station: Some("上海虹桥".to_string()),
    };
    let rows = store.list(&filter).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].runs, 3);
    assert_eq!(rows[0].created + rows[0].updated, 3);
    assert_eq!(rows[0].last_at, "2026-12-01T00:00:00.000Z");
    let effects = store.list_plan_effects(&filter).unwrap();
    assert_eq!(effects.len(), 1);
    assert_eq!(effects[0].plans_added, 3);

    let all = DiscoveryStatsFilter::default();
    assert_eq!(store.list(&all).unwrap().len(), 2);
    assert_eq!(
        store
            .list(&DiscoveryStatsFilter {
                from: Some("2026-12-06".to_string()),
                to: Some("2026-12-05".to_string()),
                station: None,
            })
            .unwrap()
            .len(),
        0
    );
}

fn audit_delta(remaining: usize) -> DiscoveryAuditDelta {
    DiscoveryAuditDelta {
        service_date: "2026-12-05".to_string(),
        from_station: "北京南".to_string(),
        to_station: "上海虹桥".to_string(),
        source: "12306-station-board".to_string(),
        cached: false,
        queried: 2,
        candidates: 5,
        missing: 3,
        attempted: 2,
        created: 1,
        updated: 1,
        unchanged: 0,
        skipped: 1,
        skip_no_train_no: 1,
        skip_not_in_sequence: 0,
        skip_sparse_stops: 0,
        skip_other: 0,
        failed: 0,
        request_failed: false,
        budget_skipped: 1,
        remaining,
        at: "2026-12-01T00:00:00.000Z".to_string(),
    }
}

#[test]
fn discovery_audit_accumulates_and_keeps_last_remaining() {
    let ledger = memory_ledger();
    let mut store = SqliteDiscoveryStatsStore { conn: ledger.conn };
    store.record(&audit_delta(1)).unwrap();
    let mut second = audit_delta(34);
    second.cached = true;
    second.request_failed = true;
    second.created = 2;
    second.attempted = 2;
    second.at = "2026-12-01T00:01:00.000Z".to_string();
    store.record(&second).unwrap();

    let rows = store.list(&DiscoveryStatsFilter::default()).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].runs, 2);
    assert_eq!(rows[0].cached_runs, 1);
    assert_eq!(rows[0].queried, 4);
    assert_eq!(rows[0].candidates, 10);
    assert_eq!(rows[0].missing, 6);
    assert_eq!(rows[0].attempted, 4);
    assert_eq!(rows[0].created, 3);
    assert_eq!(rows[0].updated, 2);
    assert_eq!(rows[0].skipped, 2);
    assert_eq!(rows[0].skip_no_train_no, 2);
    assert_eq!(rows[0].request_failures, 1);
    assert_eq!(rows[0].last_remaining, 34);
    assert_eq!(rows[0].last_at, "2026-12-01T00:01:00.000Z");

    let mut invalid = audit_delta(0);
    invalid.service_date = "2026-13-01".to_string();
    store.record(&invalid).unwrap();
    let mut empty_station = audit_delta(0);
    empty_station.from_station = String::new();
    store.record(&empty_station).unwrap();
    assert_eq!(
        store.list(&DiscoveryStatsFilter::default()).unwrap().len(),
        1
    );
}

#[test]
fn discovery_plan_effect_aggregates_added_and_unchanged_runs() {
    let ledger = memory_ledger();
    let store = SqliteDiscoveryStatsStore { conn: ledger.conn };
    let mut first = DiscoveryPlanEffectDelta {
        service_date: "2026-12-05".to_string(),
        from_station: "北京南".to_string(),
        to_station: "上海虹桥".to_string(),
        plans_before: 2,
        plans_after: 4,
        at: "2026-12-01T00:00:00.000Z".to_string(),
    };
    store.record_plan_effect(&first).unwrap();
    first.plans_before = 4;
    first.plans_after = 4;
    first.at = "2026-12-01T00:01:00.000Z".to_string();
    store.record_plan_effect(&first).unwrap();

    let effects = store
        .list_plan_effects(&DiscoveryStatsFilter::default())
        .unwrap();
    assert_eq!(effects.len(), 1);
    assert_eq!(effects[0].runs, 2);
    assert_eq!(effects[0].plans_before, 6);
    assert_eq!(effects[0].plans_after, 8);
    assert_eq!(effects[0].plans_added, 2);
    assert_eq!(effects[0].improved_runs, 1);
    assert_eq!(effects[0].unchanged_runs, 1);
    assert_eq!(effects[0].last_at, "2026-12-01T00:01:00.000Z");
}

#[test]
fn json_cache_hits_until_expiry_and_drops_corrupt_values() {
    let ledger = memory_ledger();
    let mut cache = SqliteJsonCache {
        conn: ledger.conn,
        now_ms: NOW,
    };
    let candidates = vec![DiscoverCandidate {
        code: "G1".to_string(),
        train_no: "240000G1".to_string(),
        from: "北京南".to_string(),
        to: "上海虹桥".to_string(),
    }];
    cache.set("station-board", "key", candidates.clone(), 1_000);
    assert_eq!(cache.get("station-board", "key"), Some(candidates.clone()));

    cache.now_ms = NOW + 1_000;
    assert_eq!(cache.get("station-board", "key"), None);
    let rows: i64 = cache
        .conn
        .query_row("SELECT COUNT(*) FROM upstream_cache", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 0);

    cache
        .conn
        .execute(
            "INSERT INTO upstream_cache (namespace, key, value, fetched_at, expires_at)
                 VALUES ('station-board', 'bad', '{oops', ?1, ?2)",
            params![NOW, NOW + 60_000],
        )
        .unwrap();
    assert_eq!(cache.get("station-board", "bad"), None);
    let rows: i64 = cache
        .conn
        .query_row("SELECT COUNT(*) FROM upstream_cache", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 0);
}
