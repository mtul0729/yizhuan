use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use super::*;
use crate::snapshot_ledger::{retry_delay_ms, should_enqueue};

const NOW: i64 = 1_798_761_600_000; // 2026-12-01T00:00:00Z

#[derive(Default)]
struct FakeStore {
    days: HashMap<String, ServiceDayRow>,
    jobs: HashMap<String, RefreshJobRow>,
    snapshots: HashMap<String, SnapshotMeta>,
    fail_staged_commit: bool,
}

impl FakeStore {
    fn add_snapshot(&mut self, service_date: &str, train_count: usize) {
        self.snapshots.insert(
            service_date.to_string(),
            SnapshotMeta {
                service_date: service_date.to_string(),
                train_count,
                data_version: "db-v1".to_string(),
                fetched_at: iso_at(NOW - 60_000).unwrap(),
                source: "db".to_string(),
                revision: 3,
                content_hash: "hash".to_string(),
            },
        );
    }

    fn day(&mut self, service_date: &str, status: ServiceDayStatus) {
        self.days.insert(
            service_date.to_string(),
            ServiceDayRow {
                service_date: service_date.to_string(),
                status,
                source: "test".to_string(),
                data_version: "v1".to_string(),
                train_count: 1,
                fetched_at: iso_at(NOW - 60_000).unwrap(),
                error: String::new(),
            },
        );
    }

    fn job(&mut self, service_date: &str, state: crate::RefreshJobState, not_before: i64) {
        self.jobs.insert(
            service_date.to_string(),
            RefreshJobRow {
                service_date: service_date.to_string(),
                state,
                priority: 100,
                attempts: 0,
                last_error: String::new(),
                not_before,
                created_at: String::new(),
                started_at: String::new(),
                finished_at: String::new(),
            },
        );
    }
}

impl SnapshotSyncStore for FakeStore {
    fn list_days(&self) -> Result<Vec<ServiceDayRow>, String> {
        let mut days: Vec<_> = self.days.values().cloned().collect();
        days.sort_by(|left, right| left.service_date.cmp(&right.service_date));
        Ok(days)
    }

    fn list_jobs(&self) -> Result<Vec<RefreshJobRow>, String> {
        let mut jobs: Vec<_> = self.jobs.values().cloned().collect();
        jobs.sort_by(|left, right| left.service_date.cmp(&right.service_date));
        Ok(jobs)
    }

    fn list_snapshot_dates(&self) -> Result<Vec<String>, String> {
        let mut dates: Vec<_> = self.snapshots.keys().cloned().collect();
        dates.sort();
        Ok(dates)
    }

    fn snapshot_meta(&self, service_date: &str) -> Result<Option<SnapshotMeta>, String> {
        Ok(self.snapshots.get(service_date).cloned())
    }

    fn enqueue(&mut self, service_date: &str, priority: i64, now_ms: i64) -> Result<bool, String> {
        if !should_enqueue(self.jobs.get(service_date), now_ms) {
            return Ok(false);
        }
        self.put_pending_job(service_date, priority, now_ms)
    }

    fn force_enqueue(
        &mut self,
        service_date: &str,
        priority: i64,
        now_ms: i64,
    ) -> Result<bool, String> {
        if self
            .jobs
            .get(service_date)
            .is_some_and(|job| job.state == crate::RefreshJobState::Running)
        {
            return Ok(false);
        }
        self.put_pending_job(service_date, priority, now_ms)
    }

    fn claim_due(&mut self, limit: usize, now_ms: i64) -> Result<Vec<RefreshJobRow>, String> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut due: Vec<_> = self
            .jobs
            .values()
            .filter(|job| job.state == crate::RefreshJobState::Pending && job.not_before <= now_ms)
            .cloned()
            .collect();
        due.sort_by(|left, right| {
            right
                .priority
                .cmp(&left.priority)
                .then_with(|| right.service_date.cmp(&left.service_date))
        });
        due.truncate(limit);
        let started_at = iso_at(now_ms)?;
        for job in &due {
            if let Some(stored) = self.jobs.get_mut(&job.service_date) {
                stored.state = crate::RefreshJobState::Running;
                stored.started_at = started_at.clone();
            }
        }
        Ok(due)
    }

    fn record_day_success(&mut self, row: &ServiceDayRow, now_ms: i64) -> Result<(), String> {
        self.days.insert(row.service_date.clone(), row.clone());
        if let Some(job) = self.jobs.get_mut(&row.service_date) {
            job.state = crate::RefreshJobState::Done;
            job.not_before = 0;
            job.last_error.clear();
            job.finished_at = iso_at(now_ms)?;
        }
        Ok(())
    }

    fn record_day_failure(
        &mut self,
        row: &ServiceDayRow,
        message: &str,
        now_ms: i64,
        max_attempts: i64,
    ) -> Result<RefreshJobRow, String> {
        self.days.insert(row.service_date.clone(), row.clone());
        let job = self
            .jobs
            .entry(row.service_date.clone())
            .or_insert_with(|| RefreshJobRow {
                service_date: row.service_date.clone(),
                state: crate::RefreshJobState::Pending,
                priority: 0,
                attempts: 0,
                last_error: String::new(),
                not_before: 0,
                created_at: iso_at(now_ms).unwrap(),
                started_at: String::new(),
                finished_at: String::new(),
            });
        job.attempts += 1;
        job.state = if job.attempts >= max_attempts {
            crate::RefreshJobState::Failed
        } else {
            crate::RefreshJobState::Pending
        };
        job.last_error = message.to_string();
        job.not_before = now_ms + retry_delay_ms(row.status, job.attempts);
        job.finished_at = iso_at(now_ms)?;
        Ok(job.clone())
    }

    fn commit_staged_day(
        &mut self,
        staged: &mut StagedSnapshotCommit,
        row: &ServiceDayRow,
        now_ms: i64,
    ) -> Result<Option<SnapshotMeta>, String> {
        if self.fail_staged_commit {
            return Err("模拟事务失败".to_string());
        }
        if !staged.has_snapshot() {
            return Ok(self.snapshots.get(&row.service_date).cloned());
        }
        let meta = SnapshotMeta {
            service_date: row.service_date.clone(),
            train_count: row.train_count,
            data_version: row.data_version.clone(),
            fetched_at: row.fetched_at.clone(),
            source: row.source.clone(),
            revision: 1,
            content_hash: "staged".to_string(),
        };
        self.snapshots
            .insert(row.service_date.clone(), meta.clone());
        self.record_day_success(row, now_ms)?;
        Ok(Some(meta))
    }
}

impl FakeStore {
    fn put_pending_job(
        &mut self,
        service_date: &str,
        priority: i64,
        now_ms: i64,
    ) -> Result<bool, String> {
        let attempts = self.jobs.get(service_date).map_or(0, |job| job.attempts);
        self.jobs.insert(
            service_date.to_string(),
            RefreshJobRow {
                service_date: service_date.to_string(),
                state: crate::RefreshJobState::Pending,
                priority,
                attempts,
                last_error: String::new(),
                not_before: 0,
                created_at: iso_at(now_ms)?,
                started_at: String::new(),
                finished_at: String::new(),
            },
        );
        Ok(true)
    }
}

struct ScriptedMaterializer {
    outcomes: VecDeque<Result<UpdateOutcome, String>>,
    calls: Vec<String>,
    staged: bool,
    staged_snapshot: bool,
    seen_existing: Vec<usize>,
}

impl ScriptedMaterializer {
    fn new(outcomes: Vec<Result<UpdateOutcome, String>>) -> Self {
        Self {
            outcomes: outcomes.into(),
            calls: Vec::new(),
            staged: false,
            staged_snapshot: true,
            seen_existing: Vec::new(),
        }
    }

    fn staged(mut self, snapshot: bool) -> Self {
        self.staged = true;
        self.staged_snapshot = snapshot;
        self
    }
}

impl SnapshotMaterializer for ScriptedMaterializer {
    fn materialize(&mut self, service_date: &str) -> Result<UpdateOutcome, String> {
        self.calls.push(service_date.to_string());
        self.outcomes
            .pop_front()
            .unwrap_or_else(|| Ok(UpdateOutcome::ok(service_date, 1, "v1")))
    }

    fn materialize_staged(
        &mut self,
        service_date: &str,
        staged: &mut StagedSnapshotCommit,
        existing_train_count: usize,
    ) -> Option<Result<UpdateOutcome, String>> {
        if !self.staged {
            return None;
        }
        self.calls.push(service_date.to_string());
        self.seen_existing.push(existing_train_count);
        let outcome = self
            .outcomes
            .pop_front()
            .unwrap_or_else(|| Ok(UpdateOutcome::ok(service_date, 1, "v1")));
        if self.staged_snapshot && outcome.as_ref().is_ok_and(|outcome| outcome.success) {
            staged
                .stage_snapshot(
                    service_date,
                    "离线数据版本：v1\n开行日期：2026/12/05\n共计1趟\n\nG1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00\n",
                    crate::SnapshotWriteOptions {
                        train_count: Some(1),
                        data_version: Some("remote-v2".to_string()),
                        fetched_at: Some(iso_at(NOW).unwrap()),
                        source: Some("lulutong".to_string()),
                    },
                )
                .expect("暂存正文应成功");
        }
        Some(outcome)
    }
}

#[test]
fn plan_and_enqueue_skip_fresh_and_blocked_days() {
    let mut store = FakeStore::default();
    store.add_snapshot("2026-12-05", 7);
    store.day("2026-12-05", ServiceDayStatus::Ok);
    store.add_snapshot("2026-12-04", 6);
    store.day("2026-12-04", ServiceDayStatus::UpstreamError);
    store.job("2026-12-04", crate::RefreshJobState::Pending, NOW + 60_000);

    let mut sync = SnapshotSynchronizer::new(&mut store, ScriptedMaterializer::new(vec![]));
    let plan = sync.plan("2026-12-05", 0, NOW).unwrap();
    let state = |date: &str| {
        plan.entries
            .iter()
            .find(|entry| entry.service_date == date)
            .unwrap()
            .state
    };
    assert_eq!(state("2026-12-05"), SnapshotPlanState::Fresh);
    assert_eq!(state("2026-12-04"), SnapshotPlanState::Blocked);
    assert_eq!(state("2026-12-03"), SnapshotPlanState::Missing);

    let planned = sync.enqueue("2026-12-05", 0, NOW).unwrap();
    assert_eq!(
        planned
            .entries
            .iter()
            .find(|entry| entry.service_date == "2026-12-03")
            .unwrap()
            .state,
        SnapshotPlanState::Missing
    );
    assert_eq!(sync.store.jobs.get("2026-12-03").unwrap().priority, 80);
    assert!(!sync.store.jobs.contains_key("2026-12-05"));
    assert_eq!(sync.store.jobs["2026-12-04"].not_before, NOW + 60_000);
}

#[test]
fn run_records_success_from_stored_meta() {
    let mut store = FakeStore::default();
    store.add_snapshot("2026-12-05", 0);
    store.job("2026-12-05", crate::RefreshJobState::Pending, 0);
    store.snapshots.get_mut("2026-12-05").unwrap().train_count = 12;
    let materializer =
        ScriptedMaterializer::new(vec![Ok(UpdateOutcome::ok("2026-12-05", 3, "remote-v2"))]);
    let mut sync = SnapshotSynchronizer::new(&mut store, materializer);

    let report = sync.run(5, NOW).unwrap();
    assert_eq!(report.refreshed, vec!["2026-12-05"]);
    assert!(report.failed.is_empty());
    assert!(report.skipped.is_empty());
    assert_eq!(report.identities, 0);
    let day = &sync.store.days["2026-12-05"];
    assert_eq!(day.status, ServiceDayStatus::Ok);
    assert_eq!(day.train_count, 12);
    assert_eq!(day.data_version, "db-v1");
    assert_eq!(day.fetched_at, iso_at(NOW).unwrap());
    assert_eq!(
        sync.store.jobs["2026-12-05"].state,
        crate::RefreshJobState::Done
    );
}

#[test]
fn success_without_snapshot_becomes_validation_failure() {
    let mut store = FakeStore::default();
    store.job("2026-12-05", crate::RefreshJobState::Pending, 0);
    let materializer =
        ScriptedMaterializer::new(vec![Ok(UpdateOutcome::ok("2026-12-05", 3, "v1"))]);
    let mut sync = SnapshotSynchronizer::new(&mut store, materializer);

    let report = sync.run(1, NOW).unwrap();
    assert!(report.refreshed.is_empty());
    assert_eq!(report.failed.len(), 1);
    assert_eq!(report.failed[0].status, ServiceDayStatus::Invalid);
    assert_eq!(report.failed[0].message, "更新器返回成功但没有生成日期快照");
    let job = &sync.store.jobs["2026-12-05"];
    assert_eq!(job.attempts, 1);
    assert_eq!(job.not_before, NOW + 24 * 60 * 60 * 1000);
    assert_eq!(
        sync.store.days["2026-12-05"].status,
        ServiceDayStatus::Invalid
    );
}

#[test]
fn materializer_error_and_failure_classes_follow_ledger() {
    let mut store = FakeStore::default();
    for date in ["2026-12-03", "2026-12-04", "2026-12-05"] {
        store.job(date, crate::RefreshJobState::Pending, 0);
    }
    let materializer = ScriptedMaterializer::new(vec![
        Err("网络超时".to_string()),
        Ok(UpdateOutcome::failed(
            "2026-12-04",
            UpdateFailure::NoService,
            "未到预售期",
        )),
        Ok(UpdateOutcome::failed(
            "2026-12-05",
            UpdateFailure::Validation,
            "校验失败",
        )),
    ]);
    let mut sync = SnapshotSynchronizer::new(&mut store, materializer);

    let report = sync.run(3, NOW).unwrap();
    assert_eq!(report.failed.len(), 3);
    assert_eq!(report.failed[0].status, ServiceDayStatus::UpstreamError);
    assert_eq!(report.failed[1].status, ServiceDayStatus::NotOnSale);
    assert_eq!(report.failed[2].status, ServiceDayStatus::Invalid);
    assert_eq!(
        sync.store.jobs["2026-12-05"].not_before,
        NOW + 2 * 60 * 1000
    );
    assert_eq!(
        sync.store.jobs["2026-12-04"].not_before,
        NOW + 6 * 60 * 60 * 1000
    );
    assert_eq!(
        sync.store.jobs["2026-12-03"].not_before,
        NOW + 24 * 60 * 60 * 1000
    );
}

#[test]
fn sync_window_reports_skipped_fresh_blocked_and_remaining() {
    let mut store = FakeStore::default();
    store.add_snapshot("2026-12-05", 7);
    store.day("2026-12-05", ServiceDayStatus::Ok);
    store.job("2026-12-04", crate::RefreshJobState::Pending, NOW + 60_000);
    store.add_snapshot("2026-12-03", 4);
    store.job("2026-12-03", crate::RefreshJobState::Pending, 0);
    let materializer =
        ScriptedMaterializer::new(vec![Ok(UpdateOutcome::ok("2026-12-03", 4, "v1"))]);
    let mut sync = SnapshotSynchronizer::new(&mut store, materializer);

    let report = sync.sync_window("2026-12-05", 0, 1, NOW).unwrap();
    assert_eq!(report.travel_date, "2026-12-05");
    assert_eq!(report.budget, 1);
    assert_eq!(report.refreshed, vec!["2026-12-03"]);
    assert_eq!(report.skipped, vec!["2026-12-04", "2026-12-05"]);
    assert_eq!(report.remaining, 1);
    assert_eq!(
        report.window.window.dates,
        vec!["2026-12-03", "2026-12-04", "2026-12-05"]
    );
}

#[test]
fn force_sync_ignores_ttl_and_backoff_but_keeps_budget() {
    let mut store = FakeStore::default();
    store.add_snapshot("2026-12-05", 7);
    store.day("2026-12-05", ServiceDayStatus::Ok);
    store.add_snapshot("2026-12-04", 6);
    store.job("2026-12-04", crate::RefreshJobState::Pending, NOW + 60_000);
    let materializer = ScriptedMaterializer::new(vec![
        Ok(UpdateOutcome::ok("2026-12-05", 7, "v2")),
        Ok(UpdateOutcome::ok("2026-12-04", 6, "v2")),
    ]);
    let mut sync = SnapshotSynchronizer::new(&mut store, materializer).with_force(true);

    let report = sync.sync_window("2026-12-05", 0, 2, NOW).unwrap();
    assert_eq!(report.refreshed, vec!["2026-12-05", "2026-12-04"]);
    assert!(report.skipped.is_empty());
    assert_eq!(report.remaining, 1);
    assert_eq!(
        report
            .entries
            .iter()
            .find(|entry| entry.service_date == "2026-12-03")
            .unwrap()
            .state,
        SnapshotPlanState::Stale
    );
}

#[test]
fn force_sync_does_not_preempt_running_day() {
    let mut store = FakeStore::default();
    store.job("2026-12-05", crate::RefreshJobState::Running, 0);
    store.job("2026-12-04", crate::RefreshJobState::Pending, NOW + 60_000);
    let mut sync =
        SnapshotSynchronizer::new(&mut store, ScriptedMaterializer::new(vec![])).with_force(true);

    let planned = sync.enqueue("2026-12-05", 0, NOW).unwrap();
    assert_eq!(
        sync.store.jobs["2026-12-05"].state,
        crate::RefreshJobState::Running
    );
    assert_eq!(sync.store.jobs["2026-12-04"].not_before, 0);
    assert!(
        planned
            .entries
            .iter()
            .all(|entry| entry.state == SnapshotPlanState::Stale)
    );
}

#[test]
fn zero_budget_marks_skipped_and_leaves_jobs_pending() {
    let mut store = FakeStore::default();
    store.job("2026-12-05", crate::RefreshJobState::Pending, 0);
    let mut sync = SnapshotSynchronizer::new(&mut store, ScriptedMaterializer::new(vec![]));

    let report = sync.run(0, NOW).unwrap();
    assert_eq!(report.skipped, vec!["budget=0"]);
    assert!(report.refreshed.is_empty());
    assert_eq!(
        sync.store.jobs["2026-12-05"].state,
        crate::RefreshJobState::Pending
    );
}

#[test]
fn run_fills_identities_for_refreshed_days() {
    let mut store = FakeStore::default();
    store.job("2026-12-05", crate::RefreshJobState::Pending, 0);
    store.add_snapshot("2026-12-05", 5);
    let materializer =
        ScriptedMaterializer::new(vec![Ok(UpdateOutcome::ok("2026-12-05", 5, "v1"))]);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let captured = Rc::clone(&seen);
    let mut sync = SnapshotSynchronizer::new(&mut store, materializer).with_identity_filler(
        move |dates: &[String], _now_ms: i64| {
            captured.borrow_mut().extend(dates.iter().cloned());
            Ok(3)
        },
    );

    let report = sync.run(1, NOW).unwrap();
    assert_eq!(report.refreshed, vec!["2026-12-05"]);
    assert_eq!(report.identities, 3);
    assert_eq!(*seen.borrow(), vec!["2026-12-05".to_string()]);
}

#[test]
fn staged_materialization_commits_snapshot_and_ledger_together() {
    let mut store = FakeStore::default();
    store.job("2026-12-05", crate::RefreshJobState::Pending, 0);
    store.add_snapshot("2026-12-05", 4);
    let materializer =
        ScriptedMaterializer::new(vec![Ok(UpdateOutcome::ok("2026-12-05", 1, "remote-v2"))])
            .staged(true);
    let mut sync = SnapshotSynchronizer::new(&mut store, materializer);

    let report = sync.run(1, NOW).unwrap();
    assert_eq!(report.refreshed, vec!["2026-12-05"]);
    assert!(report.failed.is_empty());
    assert_eq!(sync.materializer.seen_existing, vec![4]);
    let meta = sync.store.snapshots.get("2026-12-05").unwrap();
    assert_eq!(meta.train_count, 1);
    assert_eq!(meta.data_version, "remote-v2");
    assert_eq!(meta.content_hash, "staged");
    let day = &sync.store.days["2026-12-05"];
    assert_eq!(day.status, ServiceDayStatus::Ok);
    assert_eq!(day.train_count, 1);
    assert_eq!(day.data_version, "remote-v2");
    assert_eq!(
        sync.store.jobs["2026-12-05"].state,
        crate::RefreshJobState::Done
    );
}

#[test]
fn staged_success_without_snapshot_is_validation_failure() {
    let mut store = FakeStore::default();
    store.job("2026-12-05", crate::RefreshJobState::Pending, 0);
    let materializer =
        ScriptedMaterializer::new(vec![Ok(UpdateOutcome::ok("2026-12-05", 1, "v1"))]).staged(false);
    let mut sync = SnapshotSynchronizer::new(&mut store, materializer);

    let report = sync.run(1, NOW).unwrap();
    assert!(report.refreshed.is_empty());
    assert_eq!(report.failed.len(), 1);
    assert_eq!(report.failed[0].status, ServiceDayStatus::Invalid);
    assert_eq!(report.failed[0].message, "更新器返回成功但没有生成日期快照");
    assert!(!sync.store.snapshots.contains_key("2026-12-05"));
    assert_eq!(
        sync.store.jobs["2026-12-05"].state,
        crate::RefreshJobState::Pending
    );
}

#[test]
fn staged_commit_error_becomes_unknown_failure() {
    let mut store = FakeStore::default();
    store.job("2026-12-05", crate::RefreshJobState::Pending, 0);
    store.fail_staged_commit = true;
    let materializer =
        ScriptedMaterializer::new(vec![Ok(UpdateOutcome::ok("2026-12-05", 1, "v1"))]).staged(true);
    let mut sync = SnapshotSynchronizer::new(&mut store, materializer);

    let report = sync.run(1, NOW).unwrap();
    assert!(report.refreshed.is_empty());
    assert_eq!(report.failed.len(), 1);
    assert_eq!(report.failed[0].status, ServiceDayStatus::UpstreamError);
    assert_eq!(report.failed[0].message, "写入快照事务失败：模拟事务失败");
    assert_eq!(
        sync.store.jobs["2026-12-05"].state,
        crate::RefreshJobState::Pending
    );
}
