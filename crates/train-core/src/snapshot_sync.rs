//! 按需同步编排：盘点窗口、入队、有限执行，再按账本重新盘点。
//!
//! 核心不打开数据库也不联网；账本读写与“如何物化某一天”都由外壳注入。
//! 这样 CLI、Web 服务与后续 Android 外壳可以共用同一套预算、退避和失败分类。

use std::collections::{HashMap, HashSet};

use serde::Serialize;

use crate::dated_snapshots::SnapshotMeta;
use crate::snapshot_commit::StagedSnapshotCommit;
use crate::snapshot_ledger::{
    DEFAULT_SNAPSHOT_MAX_ATTEMPTS, DEFAULT_SNAPSHOT_TTL_MS, RefreshJobRow, ServiceDayRow,
    ServiceDayStatus, SnapshotPlanEntry, SnapshotPlanState, SnapshotWindow, failure_status,
    plan_snapshot_dates, snapshot_priority, snapshot_window,
};

/// 更新器失败分类，与 TypeScript `UpdateFailure` 对齐。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum UpdateFailure {
    Network,
    NoService,
    Validation,
    Unknown,
}

impl UpdateFailure {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Network => "network",
            Self::NoService => "no-service",
            Self::Validation => "validation",
            Self::Unknown => "unknown",
        }
    }
}

/// 一次物化的结果；外壳负责真正抓取并写入快照正文。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateOutcome {
    pub success: bool,
    pub message: String,
    pub train_count: usize,
    pub station_count: usize,
    pub new_stations: usize,
    pub temp_trains: usize,
    pub version: String,
    pub service_date: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub snapshot_date: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<UpdateFailure>,
}

impl UpdateOutcome {
    pub fn empty(service_date: &str) -> Self {
        Self {
            success: false,
            message: String::new(),
            train_count: 0,
            station_count: 0,
            new_stations: 0,
            temp_trains: 0,
            version: String::new(),
            service_date: service_date.to_string(),
            snapshot_date: String::new(),
            failure: None,
        }
    }

    pub fn ok(service_date: &str, train_count: usize, version: &str) -> Self {
        Self {
            success: true,
            train_count,
            version: version.to_string(),
            ..Self::empty(service_date)
        }
    }

    pub fn failed(_service_date: &str, failure: UpdateFailure, message: &str) -> Self {
        Self {
            message: message.to_string(),
            failure: Some(failure),
            ..Self::empty("")
        }
    }
}

/// 同步编排需要的持久化能力；SQLite 适配器由外壳实现。
pub trait SnapshotSyncStore {
    fn list_days(&self) -> Result<Vec<ServiceDayRow>, String>;
    fn list_jobs(&self) -> Result<Vec<RefreshJobRow>, String>;
    fn list_snapshot_dates(&self) -> Result<Vec<String>, String>;
    fn snapshot_meta(&self, service_date: &str) -> Result<Option<SnapshotMeta>, String>;
    fn enqueue(&mut self, service_date: &str, priority: i64, now_ms: i64) -> Result<bool, String>;
    /// 强制入队：忽略失败退避，但不抢占正在执行的任务。
    fn force_enqueue(
        &mut self,
        service_date: &str,
        priority: i64,
        now_ms: i64,
    ) -> Result<bool, String>;
    fn claim_due(&mut self, limit: usize, now_ms: i64) -> Result<Vec<RefreshJobRow>, String>;
    fn record_day_success(&mut self, row: &ServiceDayRow, now_ms: i64) -> Result<(), String>;
    fn record_day_failure(
        &mut self,
        row: &ServiceDayRow,
        message: &str,
        now_ms: i64,
        max_attempts: i64,
    ) -> Result<RefreshJobRow, String>;
    /// 单事务提交暂存正文、身份、状态与账本；返回提交后的快照元数据。
    fn commit_staged_day(
        &mut self,
        staged: &mut StagedSnapshotCommit,
        row: &ServiceDayRow,
        now_ms: i64,
    ) -> Result<Option<SnapshotMeta>, String>;
}

/// 物化一个服务日；返回的成功结果仍需账本确认正文确实已落库。
pub trait SnapshotMaterializer {
    fn materialize(&mut self, service_date: &str) -> Result<UpdateOutcome, String>;

    /// 直接写入调用方准备的暂存区；返回 `None` 表示该更新器不支持暂存提交。
    ///
    /// `existing_train_count` 是数据库中已有的当日车次数，用于更新器在写库前
    /// 做明显错误日期的合理性保护。
    fn materialize_staged(
        &mut self,
        _service_date: &str,
        _staged: &mut StagedSnapshotCommit,
        _existing_train_count: usize,
    ) -> Option<Result<UpdateOutcome, String>> {
        None
    }
}

impl<F> SnapshotMaterializer for F
where
    F: FnMut(&str) -> Result<UpdateOutcome, String>,
{
    fn materialize(&mut self, service_date: &str) -> Result<UpdateOutcome, String> {
        self(service_date)
    }
}

/// 同步完成后的车次身份补全；网络与数据库访问由外壳实现。
///
/// 传入的是本轮成功刷新的服务日；即使为空也会调用，便于外壳顺带导入站名电报码。
pub trait TrainIdentityFiller {
    fn fill_identities(&mut self, service_dates: &[String], now_ms: i64) -> Result<usize, String>;
}

impl<F> TrainIdentityFiller for F
where
    F: FnMut(&[String], i64) -> Result<usize, String>,
{
    fn fill_identities(&mut self, service_dates: &[String], now_ms: i64) -> Result<usize, String> {
        self(service_dates, now_ms)
    }
}

/// 盘点结果，对应 TypeScript `SnapshotPlanResult`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotPlanResult {
    pub window: SnapshotWindow,
    pub entries: Vec<SnapshotPlanEntry>,
}

/// 单次 `run` 的失败项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotRefreshFailure {
    pub service_date: String,
    pub status: ServiceDayStatus,
    pub message: String,
}

/// 单次 `run` 的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotRunReport {
    pub refreshed: Vec<String>,
    pub failed: Vec<SnapshotRefreshFailure>,
    pub skipped: Vec<String>,
    pub identities: usize,
}

/// 一次完整“盘点 → 入队 → 有限刷新 → 重新盘点”的报告。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotSyncReport {
    pub travel_date: String,
    pub window: SnapshotPlanResult,
    pub budget: usize,
    pub refreshed: Vec<String>,
    pub failed: Vec<SnapshotRefreshFailure>,
    pub skipped: Vec<String>,
    pub remaining: usize,
    pub identities: usize,
    pub entries: Vec<SnapshotPlanEntry>,
}

pub struct SnapshotSynchronizer<'a, S, M>
where
    S: SnapshotSyncStore,
    M: SnapshotMaterializer,
{
    store: &'a mut S,
    materializer: M,
    identity_filler: Option<Box<dyn TrainIdentityFiller + 'a>>,
    ttl_ms: i64,
    max_attempts: i64,
    force: bool,
}

impl<'a, S, M> SnapshotSynchronizer<'a, S, M>
where
    S: SnapshotSyncStore,
    M: SnapshotMaterializer,
{
    pub fn new(store: &'a mut S, materializer: M) -> Self {
        Self {
            store,
            materializer,
            identity_filler: None,
            ttl_ms: DEFAULT_SNAPSHOT_TTL_MS,
            max_attempts: DEFAULT_SNAPSHOT_MAX_ATTEMPTS,
            force: false,
        }
    }

    pub fn with_limits(mut self, ttl_ms: i64, max_attempts: i64) -> Self {
        self.ttl_ms = ttl_ms.max(0);
        self.max_attempts = max_attempts.max(1);
        self
    }

    /// 强制刷新整窗：绕过 TTL 与失败退避，但仍受预算限制且不抢占 running。
    pub fn with_force(mut self, force: bool) -> Self {
        self.force = force;
        self
    }

    pub fn with_identity_filler<F>(mut self, filler: F) -> Self
    where
        F: TrainIdentityFiller + 'a,
    {
        self.identity_filler = Some(Box::new(filler));
        self
    }

    /// 只读盘点：不触发网络，也不入队。
    pub fn plan(
        &self,
        travel_date: &str,
        days: i32,
        now_ms: i64,
    ) -> Result<SnapshotPlanResult, String> {
        if !crate::dated_snapshots::is_iso_date(travel_date) {
            return Err(format!("乘车日期不合法：{travel_date}"));
        }
        let window = snapshot_window(travel_date, days);
        let entries = self.plan_entries(&window, now_ms)?;
        Ok(SnapshotPlanResult { window, entries })
    }

    /// 入队窗口内缺少或过期的服务日；force 时整窗重抓，但仍不抢占 running。
    pub fn enqueue(
        &mut self,
        travel_date: &str,
        days: i32,
        now_ms: i64,
    ) -> Result<SnapshotPlanResult, String> {
        let window = snapshot_window(travel_date, days);
        let entries = self.plan_entries(&window, now_ms)?;
        for entry in &entries {
            if !self.force
                && !matches!(
                    entry.state,
                    SnapshotPlanState::Missing | SnapshotPlanState::Stale
                )
            {
                continue;
            }
            let priority = snapshot_priority(travel_date, &entry.service_date);
            if self.force {
                self.store
                    .force_enqueue(&entry.service_date, priority, now_ms)?;
            } else {
                self.store.enqueue(&entry.service_date, priority, now_ms)?;
            }
        }
        let entries = self.plan_entries_with_force(&window, now_ms, self.force)?;
        Ok(SnapshotPlanResult { window, entries })
    }

    /// 执行最多 `budget` 个到期任务；物化失败只记账，不中断其他日期。
    pub fn run(&mut self, budget: usize, now_ms: i64) -> Result<SnapshotRunReport, String> {
        let jobs = self.store.claim_due(budget, now_ms)?;
        let mut refreshed = Vec::new();
        let mut failed = Vec::new();
        let mut skipped = Vec::new();
        if budget == 0 {
            skipped.push("budget=0".to_string());
        }
        for job in jobs {
            let existing = self.store.snapshot_meta(&job.service_date)?;
            let existing_train_count = existing.as_ref().map_or(0, |meta| meta.train_count);
            let mut staged = StagedSnapshotCommit::new(&job.service_date).ok();
            let staged_result = match staged.as_mut() {
                Some(staged) => self.materializer.materialize_staged(
                    &job.service_date,
                    staged,
                    existing_train_count,
                ),
                None => None,
            };
            let used_staged = staged_result.is_some();
            let mut outcome = staged_result
                .unwrap_or_else(|| self.materializer.materialize(&job.service_date))
                .unwrap_or_else(|message| {
                    UpdateOutcome::failed(&job.service_date, UpdateFailure::Unknown, &message)
                });
            let stored = if used_staged {
                None
            } else {
                self.store.snapshot_meta(&job.service_date)?
            };
            if outcome.success {
                if used_staged {
                    if !staged
                        .as_ref()
                        .is_some_and(StagedSnapshotCommit::has_snapshot)
                    {
                        outcome.success = false;
                        outcome.failure = Some(UpdateFailure::Validation);
                        outcome.message = "更新器返回成功但没有生成日期快照".to_string();
                    }
                } else if stored.is_none() {
                    outcome.success = false;
                    outcome.failure = Some(UpdateFailure::Validation);
                    outcome.message = "更新器返回成功但没有生成日期快照".to_string();
                }
            }
            if outcome.success {
                let train_count = match stored.as_ref() {
                    Some(meta) if meta.train_count > 0 => meta.train_count,
                    _ => outcome.train_count,
                };
                let data_version = match stored.as_ref() {
                    Some(meta) if !meta.data_version.is_empty() => meta.data_version.clone(),
                    _ => outcome.version.clone(),
                };
                let row = ServiceDayRow {
                    service_date: job.service_date.clone(),
                    status: ServiceDayStatus::Ok,
                    source: "lulutong".to_string(),
                    data_version,
                    train_count,
                    fetched_at: iso_at(now_ms)?,
                    error: String::new(),
                };
                let commit = if used_staged {
                    self.store.commit_staged_day(
                        staged.as_mut().expect("staged 已确认存在"),
                        &row,
                        now_ms,
                    )
                } else {
                    self.store
                        .record_day_success(&row, now_ms)
                        .map(|()| stored.clone())
                };
                match commit {
                    Ok(_) => {
                        refreshed.push(job.service_date);
                        continue;
                    }
                    Err(error) => {
                        outcome.success = false;
                        outcome.failure = Some(UpdateFailure::Unknown);
                        outcome.message = format!("写入快照事务失败：{error}");
                    }
                }
            }
            let status = failure_status(outcome.failure.map(UpdateFailure::as_str));
            let message = if outcome.message.is_empty() {
                "同步失败".to_string()
            } else {
                outcome.message.clone()
            };
            let row = ServiceDayRow {
                service_date: job.service_date.clone(),
                status,
                source: "lulutong".to_string(),
                data_version: outcome.version,
                train_count: outcome.train_count,
                fetched_at: String::new(),
                error: message.clone(),
            };
            self.store
                .record_day_failure(&row, &message, now_ms, self.max_attempts)?;
            failed.push(SnapshotRefreshFailure {
                service_date: job.service_date,
                status,
                message,
            });
        }
        let identities = match self.identity_filler.as_mut() {
            Some(filler) => filler
                .fill_identities(&refreshed, now_ms)
                .map_err(|error| format!("补车次身份失败：{error}"))?,
            None => 0,
        };
        Ok(SnapshotRunReport {
            refreshed,
            failed,
            skipped,
            identities,
        })
    }

    /// 一次完整的同步窗口；返回重新盘点后的剩余状态。
    pub fn sync_window(
        &mut self,
        travel_date: &str,
        days: i32,
        budget: usize,
        now_ms: i64,
    ) -> Result<SnapshotSyncReport, String> {
        let planned = self.enqueue(travel_date, days, now_ms)?;
        let mut skipped: Vec<String> = if self.force {
            Vec::new()
        } else {
            planned
                .entries
                .iter()
                .filter(|entry| {
                    matches!(
                        entry.state,
                        SnapshotPlanState::Fresh | SnapshotPlanState::Blocked
                    )
                })
                .map(|entry| entry.service_date.clone())
                .collect()
        };
        let run = self.run(budget, now_ms)?;
        let entries = self.plan_entries_with_force(&planned.window, now_ms, self.force)?;
        skipped.extend(run.skipped);
        Ok(SnapshotSyncReport {
            travel_date: travel_date.to_string(),
            window: planned,
            budget,
            refreshed: run.refreshed,
            failed: run.failed,
            skipped,
            remaining: entries
                .iter()
                .filter(|entry| entry.state != SnapshotPlanState::Fresh)
                .count(),
            identities: run.identities,
            entries,
        })
    }

    fn plan_entries(
        &self,
        window: &SnapshotWindow,
        now_ms: i64,
    ) -> Result<Vec<SnapshotPlanEntry>, String> {
        self.plan_entries_with_force(window, now_ms, false)
    }

    fn plan_entries_with_force(
        &self,
        window: &SnapshotWindow,
        now_ms: i64,
        force: bool,
    ) -> Result<Vec<SnapshotPlanEntry>, String> {
        let days: HashMap<String, ServiceDayRow> = self
            .store
            .list_days()?
            .into_iter()
            .map(|day| (day.service_date.clone(), day))
            .collect();
        let jobs: HashMap<String, RefreshJobRow> = self
            .store
            .list_jobs()?
            .into_iter()
            .map(|job| (job.service_date.clone(), job))
            .collect();
        let files: HashSet<String> = self.store.list_snapshot_dates()?.into_iter().collect();
        let mut entries = plan_snapshot_dates(
            window,
            &days,
            &jobs,
            |service_date| files.contains(service_date),
            now_ms,
            self.ttl_ms,
        );
        if force {
            for entry in &mut entries {
                if jobs.get(&entry.service_date).is_some_and(|job| {
                    matches!(
                        job.state,
                        crate::RefreshJobState::Pending | crate::RefreshJobState::Running
                    )
                }) {
                    entry.state = SnapshotPlanState::Stale;
                }
            }
        }
        Ok(entries)
    }
}

fn iso_at(now_ms: i64) -> Result<String, String> {
    jiff::Timestamp::from_millisecond(now_ms)
        .map(|timestamp| timestamp.to_string())
        .map_err(|error| format!("时间戳超出可表示范围：{error}"))
}

#[cfg(test)]
mod tests;
