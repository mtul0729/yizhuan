use rusqlite::params;
use train_core::{
    DEFAULT_SNAPSHOT_TTL_MS, RefreshJobState, RunStatus, ServiceDayStatus, ServiceStatusRecord,
    SnapshotPlanState, SnapshotWriteOptions, StagedSnapshotCommit, TrainIdentityRecord,
    snapshot_window,
};

use super::super::{PruneCounts, ServiceStatusCoverage};
use super::support::{
    NOW, add_aux_rows, add_snapshot, day_row, memory_ledger, running_ledger, stage_all,
    stored_text, timetable,
};
use crate::snapshots::shared::iso_at;

#[test]
fn enqueue_skips_running_and_future_pending_jobs() {
    let mut ledger = memory_ledger();
    assert!(ledger.enqueue("2026-12-05", 100, NOW).unwrap());
    let job = ledger.get_job("2026-12-05").unwrap().unwrap();
    assert_eq!(job.state, RefreshJobState::Pending);
    assert_eq!(job.priority, 100);
    assert_eq!(job.attempts, 0);
    assert!(!job.created_at.is_empty());

    // 到期的 pending 任务可以重新入队并更新优先级，但尝试次数保留。
    ledger
        .conn
        .execute(
            "UPDATE refresh_job SET attempts = 3 WHERE key = '2026-12-05'",
            [],
        )
        .unwrap();
    assert!(ledger.enqueue("2026-12-05", 70, NOW).unwrap());
    let job = ledger.get_job("2026-12-05").unwrap().unwrap();
    assert_eq!(job.priority, 70);
    assert_eq!(job.attempts, 3);

    let claimed = ledger.claim_due(1, NOW).unwrap();
    assert_eq!(claimed.len(), 1);
    assert_eq!(
        ledger.get_job("2026-12-05").unwrap().unwrap().state,
        RefreshJobState::Running
    );
    assert!(!ledger.enqueue("2026-12-05", 100, NOW).unwrap());

    assert!(ledger.enqueue("2026-12-06", 100, NOW).unwrap());
    ledger
        .conn
        .execute(
            "UPDATE refresh_job SET not_before = ?1 WHERE key = '2026-12-06'",
            params![NOW + 60_000],
        )
        .unwrap();
    assert!(!ledger.enqueue("2026-12-06", 100, NOW).unwrap());
    assert!(ledger.enqueue("2026-12-06", 100, NOW + 60_000).unwrap());
}

#[test]
fn force_enqueue_bypasses_backoff_but_skips_running() {
    let mut ledger = memory_ledger();
    assert!(ledger.enqueue("2026-12-05", 100, NOW).unwrap());
    ledger
        .conn
        .execute(
            "UPDATE refresh_job SET state = 'failed', attempts = 5, not_before = ?1
             WHERE key = '2026-12-05'",
            params![NOW + 60_000],
        )
        .unwrap();
    assert!(!ledger.enqueue("2026-12-05", 100, NOW).unwrap());
    assert!(ledger.force_enqueue("2026-12-05", 100, NOW).unwrap());
    let job = ledger.get_job("2026-12-05").unwrap().unwrap();
    assert_eq!(job.state, RefreshJobState::Pending);
    assert_eq!(job.attempts, 0);
    assert_eq!(job.not_before, 0);

    ledger.claim_due(1, NOW).unwrap();
    assert!(!ledger.force_enqueue("2026-12-05", 100, NOW).unwrap());
}

#[test]
fn claim_orders_by_priority_then_newest_date_and_marks_running() {
    let mut ledger = memory_ledger();
    assert!(ledger.enqueue("2026-12-03", 80, NOW).unwrap());
    assert!(ledger.enqueue("2026-12-04", 80, NOW).unwrap());
    assert!(ledger.enqueue("2026-12-05", 100, NOW).unwrap());

    let first = ledger.claim_due(2, NOW).unwrap();
    assert_eq!(
        first
            .iter()
            .map(|job| job.service_date.as_str())
            .collect::<Vec<_>>(),
        vec!["2026-12-05", "2026-12-04"]
    );
    let second = ledger.claim_due(2, NOW).unwrap();
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].service_date, "2026-12-03");
    assert!(ledger.claim_due(2, NOW).unwrap().is_empty());
    assert!(ledger.claim_due(0, NOW).unwrap().is_empty());
    assert!(
        ledger
            .list_jobs()
            .unwrap()
            .iter()
            .all(|job| job.state == RefreshJobState::Running && !job.started_at.is_empty())
    );
}

#[test]
fn success_writes_day_and_finishes_job_in_one_transaction() {
    let mut ledger = memory_ledger();
    assert!(ledger.enqueue("2026-12-05", 100, NOW).unwrap());
    assert_eq!(ledger.claim_due(1, NOW).unwrap().len(), 1);

    let row = day_row("2026-12-05", ServiceDayStatus::Ok);
    ledger.record_day_success(&row, NOW).unwrap();

    let day = ledger.get_day("2026-12-05").unwrap().unwrap();
    assert_eq!(day.status, ServiceDayStatus::Ok);
    assert_eq!(day.train_count, 3);
    assert_eq!(day.fetched_at, row.fetched_at);
    let job = ledger.get_job("2026-12-05").unwrap().unwrap();
    assert_eq!(job.state, RefreshJobState::Done);
    assert_eq!(job.not_before, 0);
    assert!(job.last_error.is_empty());
    assert!(!job.finished_at.is_empty());
}

#[test]
fn failure_records_backoff_attempts_and_status() {
    let mut ledger = memory_ledger();
    assert!(ledger.enqueue("2026-12-05", 100, NOW).unwrap());
    assert_eq!(ledger.claim_due(1, NOW).unwrap().len(), 1);
    let mut row = day_row("2026-12-05", ServiceDayStatus::UpstreamError);
    row.error = "网络失败".to_string();

    let job = ledger.record_day_failure(&row, "网络失败", NOW, 5).unwrap();
    assert_eq!(job.state, RefreshJobState::Pending);
    assert_eq!(job.attempts, 1);
    assert_eq!(job.not_before, NOW + 2 * 60 * 1000);
    assert_eq!(job.last_error, "网络失败");
    let day = ledger.get_day("2026-12-05").unwrap().unwrap();
    assert_eq!(day.status, ServiceDayStatus::UpstreamError);
    assert_eq!(day.error, "网络失败");

    assert!(ledger.claim_due(1, NOW).unwrap().is_empty());
    assert_eq!(ledger.claim_due(1, NOW + 2 * 60 * 1000).unwrap().len(), 1);
    let job = ledger
        .record_day_failure(&row, "再次失败", NOW + 2 * 60 * 1000, 2)
        .unwrap();
    assert_eq!(job.state, RefreshJobState::Failed);
    assert_eq!(job.attempts, 2);
    assert_eq!(job.not_before, NOW + 2 * 60 * 1000 + 8 * 60 * 1000);

    for (service_date, status, delay) in [
        (
            "2026-12-06",
            ServiceDayStatus::NotOnSale,
            6 * 60 * 60 * 1000,
        ),
        ("2026-12-07", ServiceDayStatus::Invalid, 24 * 60 * 60 * 1000),
    ] {
        assert!(ledger.enqueue(service_date, 100, NOW).unwrap());
        assert_eq!(ledger.claim_due(1, NOW).unwrap().len(), 1);
        let mut failure = day_row(service_date, status);
        failure.error = "失败".to_string();
        let job = ledger.record_day_failure(&failure, "失败", NOW, 5).unwrap();
        assert_eq!(job.not_before, NOW + delay);
    }
}

#[test]
fn plan_uses_ttl_file_existence_and_blocked_backoff() {
    let mut ledger = memory_ledger();
    add_snapshot(&ledger, "2026-12-05", 3);
    ledger
        .save_day(&day_row("2026-12-05", ServiceDayStatus::Ok))
        .unwrap();
    assert!(ledger.enqueue("2026-12-04", 90, NOW).unwrap());
    ledger
        .conn
        .execute(
            "UPDATE refresh_job SET not_before = ?1, last_error = '退避中' \
                 WHERE key = '2026-12-04'",
            params![NOW + 60_000],
        )
        .unwrap();

    let window = snapshot_window("2026-12-05", 0);
    let entries = ledger
        .plan_entries(&window, NOW, DEFAULT_SNAPSHOT_TTL_MS)
        .unwrap();
    let by_date = |date: &str| {
        entries
            .iter()
            .find(|entry| entry.service_date == date)
            .unwrap()
    };
    assert_eq!(by_date("2026-12-05").state, SnapshotPlanState::Fresh);
    assert_eq!(by_date("2026-12-05").train_count, 3);
    assert_eq!(by_date("2026-12-04").state, SnapshotPlanState::Blocked);
    assert_eq!(by_date("2026-12-04").error, "退避中");
    assert_eq!(by_date("2026-12-03").state, SnapshotPlanState::Missing);

    let expired = ledger
        .plan_entries(
            &window,
            NOW + DEFAULT_SNAPSHOT_TTL_MS,
            DEFAULT_SNAPSHOT_TTL_MS,
        )
        .unwrap();
    assert_eq!(
        expired
            .iter()
            .find(|entry| entry.service_date == "2026-12-05")
            .unwrap()
            .state,
        SnapshotPlanState::Stale
    );
}

#[test]
fn prune_removes_snapshot_rows_ledger_statuses_and_identities() {
    let mut ledger = memory_ledger();
    for (service_date, train_count) in [
        ("2026-11-20", 1),
        ("2026-11-28", 2),
        ("2026-12-05", 3),
        ("2027-06-01", 4),
    ] {
        add_snapshot(&ledger, service_date, train_count);
        add_aux_rows(&ledger, service_date);
    }
    for service_date in ["2026-11-20", "2026-12-05"] {
        ledger
            .save_day(&day_row(service_date, ServiceDayStatus::Ok))
            .unwrap();
        assert!(ledger.enqueue(service_date, 100, NOW).unwrap());
    }
    for (service_date, checked_at) in [
        ("2026-11-20", NOW - 8 * 24 * 60 * 60 * 1000),
        ("2026-12-05", NOW - 24 * 60 * 60 * 1000),
    ] {
        ledger
            .conn
            .execute(
                "INSERT INTO train_service_status
                       (train_code, service_date, status, checked_at)
                     VALUES ('G1', ?1, 1, ?2)",
                params![service_date, checked_at],
            )
            .unwrap();
    }

    let options = train_core::RetentionOptions {
        keep_past_days: 1,
        ..train_core::RetentionOptions::new("2026-12-05")
    };
    let dates = ledger.list_snapshot_dates().unwrap();
    let plan = train_core::plan_retention(&dates, &options).unwrap();
    assert_eq!(plan.keep_from, "2026-12-04");
    assert_eq!(plan.keep_to, "9999-12-31");
    assert_eq!(plan.removed, vec!["2026-11-20", "2026-11-28"]);

    let counts = ledger.prune(&plan, NOW).unwrap();
    assert_eq!(
        counts,
        PruneCounts {
            ledger_rows: 2,
            service_status_rows: 1,
            identity_rows: 2,
        }
    );
    assert_eq!(
        ledger.list_snapshot_dates().unwrap(),
        vec!["2026-12-05", "2027-06-01"]
    );
    assert!(ledger.get_day("2026-11-20").unwrap().is_none());
    assert!(ledger.get_day("2026-12-05").unwrap().is_some());
    assert!(ledger.get_job("2026-11-20").unwrap().is_none());
    assert!(ledger.get_job("2026-12-05").unwrap().is_some());
    let remaining_aux: i64 = ledger
        .conn
        .query_row(
            "SELECT COUNT(*) FROM station_departure WHERE service_date = '2026-11-20'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(remaining_aux, 0);
    let remaining_status: i64 = ledger
        .conn
        .query_row("SELECT COUNT(*) FROM train_service_status", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(remaining_status, 1);
}

#[test]
fn prune_protects_latest_snapshot_ledger_rows() {
    let mut ledger = memory_ledger();
    add_snapshot(&ledger, "2020-01-01", 1);
    add_aux_rows(&ledger, "2020-01-01");
    ledger
        .save_day(&day_row("2020-01-01", ServiceDayStatus::Ok))
        .unwrap();
    assert!(ledger.enqueue("2020-01-01", 100, NOW).unwrap());

    let options = train_core::RetentionOptions::new("2026-12-05");
    let dates = ledger.list_snapshot_dates().unwrap();
    let plan = train_core::plan_retention(&dates, &options).unwrap();
    assert!(plan.removed.is_empty());

    let counts = ledger.prune(&plan, NOW).unwrap();
    assert_eq!(counts.ledger_rows, 0);
    assert_eq!(counts.identity_rows, 0);
    assert_eq!(ledger.list_snapshot_dates().unwrap(), vec!["2020-01-01"]);
    assert!(ledger.get_day("2020-01-01").unwrap().is_some());
    assert!(ledger.get_job("2020-01-01").unwrap().is_some());
}

#[test]
fn commit_staged_writes_snapshot_identity_status_and_ledger() {
    let date = "2026-12-05";
    let mut ledger = running_ledger(date);
    ledger
        .conn
        .execute(
            "INSERT INTO station_identity
                   (station_name, telecode, source, updated_at, source_priority)
                 VALUES ('甲', 'JIA', '12306', ?1, 100)",
            params![NOW],
        )
        .unwrap();
    let mut staged = StagedSnapshotCommit::new(date).unwrap();
    stage_all(&mut staged, date);

    let meta = ledger
        .commit_staged(&mut staged, NOW, Some(&day_row(date, ServiceDayStatus::Ok)))
        .unwrap()
        .unwrap();
    assert_eq!(meta.revision, 1);
    assert_eq!(meta.train_count, 1);

    let text = stored_text(&ledger, date);
    assert!(text.contains("@train_no 24000000G10L\nG1"));
    assert!(text.contains("甲站\t08:00\t08:00\tJIA"));
    let (revision, index_revision): (i64, i64) = ledger
        .conn
        .query_row(
            "SELECT revision, station_index_revision FROM dated_snapshot
                 WHERE service_date = ?1",
            params![date],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(revision, 1);
    assert_eq!(index_revision, 1);
    let (train_no, cancelled, stops): (String, i64, i64) = ledger
        .conn
        .query_row(
            "SELECT s.train_no, s.cancelled,
                    (SELECT COUNT(*) FROM train_stop t
                      WHERE t.service_date = s.service_date AND t.train_code = s.train_code)
             FROM train_schedule s
             WHERE s.service_date = ?1 AND s.train_code = 'G1'",
            params![date],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(train_no, "24000000G10L");
    assert_eq!(cancelled, 0);
    assert_eq!(stops, 2);
    let (second_station, second_code): (String, String) = ledger
        .conn
        .query_row(
            "SELECT station_name, station_code FROM train_stop
             WHERE service_date = ?1 AND train_code = 'G1' AND stop_sequence = 1",
            params![date],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(second_station, "乙站");
    assert_eq!(second_code, "");

    let (status, status_revision, train_no): (i64, i64, String) = ledger
        .conn
        .query_row(
            "SELECT status, snapshot_revision, train_no FROM train_service_status
                 WHERE train_code = 'G1' AND service_date = ?1",
            params![date],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(status, RunStatus::Running.as_i64());
    assert_eq!(status_revision, 1);
    assert_eq!(train_no, "24000000G10L");

    assert_eq!(
        ledger.get_day(date).unwrap().unwrap().status,
        ServiceDayStatus::Ok
    );
    assert_eq!(
        ledger.get_job(date).unwrap().unwrap().state,
        RefreshJobState::Done
    );
    // 身份补写不算排班变化，版本不因 @train_no 再升一级。
    assert_eq!(stored_text(&ledger, date), text);
}

#[test]
fn service_status_coverage_filters_revision_and_train_no() {
    let ledger = memory_ledger();
    add_snapshot(&ledger, "2026-12-05", 5);
    ledger
        .conn
        .execute(
            "UPDATE dated_snapshot SET revision = 2 WHERE service_date = '2026-12-05'",
            [],
        )
        .unwrap();
    for (code, train_no) in [("G1", "T1"), ("G2", "T2"), ("G3", "T3"), ("G5", "T5")] {
        ledger
            .conn
            .execute(
                "INSERT INTO train_identity
                   (train_code, service_date, train_no, snapshot_revision, checked_at, source,
                    source_priority)
                 VALUES (?1, '2026-12-05', ?2, 2, ?3, '12306', 100)",
                params![code, train_no, NOW],
            )
            .unwrap();
    }
    for (code, status, checked_at, revision, train_no) in [
        ("G1", RunStatus::Running, 1_000, 2, ""),
        ("G2", RunStatus::Stopped, 2_000, 2, "T2"),
        ("G3", RunStatus::Unknown, 3_000, 2, ""),
        ("G4", RunStatus::Running, 4_000, 1, ""),
        ("G5", RunStatus::Running, 5_000, 2, "WRONG"),
    ] {
        ledger
            .conn
            .execute(
                "INSERT INTO train_service_status
                   (train_code, service_date, status, checked_at, source, snapshot_revision,
                    train_no)
                 VALUES (?1, '2026-12-05', ?2, ?3, '12306', ?4, ?5)",
                params![code, status.as_i64(), checked_at, revision, train_no],
            )
            .unwrap();
    }

    assert_eq!(
        ledger.service_status_coverage("2026-12-05").unwrap(),
        ServiceStatusCoverage {
            service_date: "2026-12-05".to_string(),
            total: 3,
            running: 1,
            stopped: 1,
            unknown: 1,
            latest_checked_at: 3_000,
        }
    );
    assert_eq!(
        ledger.service_status_coverage("bad").unwrap(),
        ServiceStatusCoverage {
            service_date: "bad".to_string(),
            total: 0,
            running: 0,
            stopped: 0,
            unknown: 0,
            latest_checked_at: 0,
        }
    );
}

#[test]
fn commit_staged_rolls_back_when_ledger_write_fails() {
    let date = "2026-12-05";
    let mut ledger = running_ledger(date);
    ledger
        .conn
        .execute_batch(
            "CREATE TRIGGER fail_service_day BEFORE INSERT ON service_day
                 BEGIN SELECT RAISE(ABORT, 'ledger down'); END;",
        )
        .unwrap();
    let mut staged = StagedSnapshotCommit::new(date).unwrap();
    stage_all(&mut staged, date);

    let error = ledger
        .commit_staged(&mut staged, NOW, Some(&day_row(date, ServiceDayStatus::Ok)))
        .unwrap_err();
    assert!(format!("{error:#}").contains("ledger down"));

    let snapshots: i64 = ledger
        .conn
        .query_row("SELECT COUNT(*) FROM dated_snapshot", [], |row| row.get(0))
        .unwrap();
    let statuses: i64 = ledger
        .conn
        .query_row("SELECT COUNT(*) FROM train_service_status", [], |row| {
            row.get(0)
        })
        .unwrap();
    let identities: i64 = ledger
        .conn
        .query_row("SELECT COUNT(*) FROM train_identity", [], |row| row.get(0))
        .unwrap();
    assert_eq!((snapshots, statuses, identities), (0, 0, 0));
    assert_eq!(
        ledger.get_job(date).unwrap().unwrap().state,
        RefreshJobState::Running
    );
}

#[test]
fn commit_without_ledger_keeps_job_running() {
    let date = "2026-12-05";
    let mut ledger = running_ledger(date);
    let mut staged = StagedSnapshotCommit::new(date).unwrap();
    stage_all(&mut staged, date);

    let meta = ledger
        .commit_staged(&mut staged, NOW, None)
        .unwrap()
        .unwrap();
    assert_eq!(meta.revision, 1);
    assert!(ledger.get_day(date).unwrap().is_none());
    assert_eq!(
        ledger.get_job(date).unwrap().unwrap().state,
        RefreshJobState::Running
    );
    let status_revision: i64 = ledger
        .conn
        .query_row(
            "SELECT snapshot_revision FROM train_service_status
                 WHERE train_code = 'G1' AND service_date = ?1",
            params![date],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(status_revision, 1);
}

#[test]
fn recommit_same_content_keeps_revision() {
    let date = "2026-12-05";
    let mut ledger = memory_ledger();
    let mut staged = StagedSnapshotCommit::new(date).unwrap();
    staged
        .stage_snapshot(
            date,
            &timetable(date),
            SnapshotWriteOptions {
                train_count: Some(1),
                ..SnapshotWriteOptions::default()
            },
        )
        .unwrap();
    assert_eq!(
        ledger
            .commit_staged(&mut staged, NOW, None)
            .unwrap()
            .unwrap()
            .revision,
        1
    );

    let mut same = StagedSnapshotCommit::new(date).unwrap();
    same.stage_snapshot(
        date,
        &timetable(date),
        SnapshotWriteOptions {
            train_count: Some(1),
            ..SnapshotWriteOptions::default()
        },
    )
    .unwrap();
    assert_eq!(
        ledger
            .commit_staged(&mut same, NOW + 1_000, None)
            .unwrap()
            .unwrap()
            .revision,
        1
    );
    let (fetched_at, index_revision): (String, i64) = ledger
        .conn
        .query_row(
            "SELECT fetched_at, station_index_revision FROM dated_snapshot
             WHERE service_date = ?1",
            params![date],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(fetched_at, iso_at(NOW + 1_000).unwrap());
    assert_eq!(index_revision, 1);

    // 同正文只更新元数据：索引重建会把它写回 revision，哨兵值可证明没有重建。
    ledger
        .conn
        .execute(
            "UPDATE dated_snapshot SET station_index_revision = 99
             WHERE service_date = ?1",
            params![date],
        )
        .unwrap();
    let mut same_again = StagedSnapshotCommit::new(date).unwrap();
    same_again
        .stage_snapshot(
            date,
            &timetable(date),
            SnapshotWriteOptions {
                train_count: Some(1),
                ..SnapshotWriteOptions::default()
            },
        )
        .unwrap();
    assert_eq!(
        ledger
            .commit_staged(&mut same_again, NOW + 1_500, None)
            .unwrap()
            .unwrap()
            .revision,
        1
    );
    let index_revision: i64 = ledger
        .conn
        .query_row(
            "SELECT station_index_revision FROM dated_snapshot WHERE service_date = ?1",
            params![date],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(index_revision, 99);

    let changed = timetable(date).replace("08:00\t08:00", "08:05\t08:05");
    let mut next = StagedSnapshotCommit::new(date).unwrap();
    next.stage_snapshot(
        date,
        &changed,
        SnapshotWriteOptions {
            train_count: Some(1),
            ..SnapshotWriteOptions::default()
        },
    )
    .unwrap();
    assert_eq!(
        ledger
            .commit_staged(&mut next, NOW + 2_000, None)
            .unwrap()
            .unwrap()
            .revision,
        2
    );
}

#[test]
fn unknown_status_cannot_overwrite_determined_status() {
    let date = "2026-12-05";
    let mut ledger = memory_ledger();
    let mut running = StagedSnapshotCommit::new(date).unwrap();
    running
        .stage_status(ServiceStatusRecord::new(
            "G1",
            date,
            RunStatus::Running,
            NOW,
            "12306",
        ))
        .unwrap();
    ledger.commit_staged(&mut running, NOW, None).unwrap();

    let mut unknown = StagedSnapshotCommit::new(date).unwrap();
    unknown
        .stage_status(ServiceStatusRecord::new(
            "G1",
            date,
            RunStatus::Unknown,
            NOW + 1_000,
            "12306",
        ))
        .unwrap();
    ledger
        .commit_staged(&mut unknown, NOW + 1_000, None)
        .unwrap();
    let (status, checked_at): (i64, i64) = ledger
        .conn
        .query_row(
            "SELECT status, checked_at FROM train_service_status
                 WHERE train_code = 'G1' AND service_date = ?1",
            params![date],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(status, RunStatus::Running.as_i64());
    assert_eq!(checked_at, NOW);

    let mut confirmed = StagedSnapshotCommit::new(date).unwrap();
    confirmed
        .stage_status(ServiceStatusRecord::new(
            "G1",
            date,
            RunStatus::Running,
            NOW + 2_000,
            "12306",
        ))
        .unwrap();
    ledger
        .commit_staged(&mut confirmed, NOW + 2_000, None)
        .unwrap();
    let checked_at: i64 = ledger
        .conn
        .query_row(
            "SELECT checked_at FROM train_service_status
                 WHERE train_code = 'G1' AND service_date = ?1",
            params![date],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(checked_at, NOW + 2_000);
}

#[test]
fn invalid_train_no_is_skipped() {
    let date = "2026-12-05";
    let mut ledger = memory_ledger();
    let mut staged = StagedSnapshotCommit::new(date).unwrap();
    staged
        .stage_snapshot(
            date,
            &timetable(date),
            SnapshotWriteOptions {
                train_count: Some(1),
                ..SnapshotWriteOptions::default()
            },
        )
        .unwrap();
    staged.stage_identity(TrainIdentityRecord::new("G1", date, "nope", NOW, "12306"));
    ledger.commit_staged(&mut staged, NOW, None).unwrap();

    let identities: i64 = ledger
        .conn
        .query_row("SELECT COUNT(*) FROM train_identity", [], |row| row.get(0))
        .unwrap();
    assert_eq!(identities, 0);
    assert!(!stored_text(&ledger, date).contains("@train_no"));
}
