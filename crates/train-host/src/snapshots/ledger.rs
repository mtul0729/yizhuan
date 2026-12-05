//! 快照同步账本、逐车覆盖与按站索引。

use std::collections::{HashMap, HashSet};
use std::path::Path;

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OptionalExtension, params};
use train_core::RetentionPlan;
use train_core::service_calendar::base_code;
use train_core::{
    RefreshJobRow, RefreshJobState, RunStatus, ServiceDayRow, SnapshotMeta, SnapshotPlanEntry,
    SnapshotSyncStore, SnapshotWindow, StagedSnapshotCommit, TrainStopOverride, TrainStopStore,
    enrich_snapshot_identity, is_iso_date, normalize_train_block, plan_snapshot_dates,
    should_enqueue, snapshot_content_hash,
};

use super::identity::{reenrich_stored_snapshot_on, write_identities_on, write_statuses_on};
use super::shared::{
    JOB_KIND, fail_job_on, finish_job_on, get_job_on, iso_at, list_days_on, list_jobs_on,
    load_station_codes_on, load_train_nos_on, map_day, map_job, merge_overrides_on,
    rebuild_schedules_on, rebuild_station_index_on, save_day_on, snapshot_meta_on,
};

/// 逐车开行状态的保留期：只清理 7 天前核验过的行。
const SERVICE_STATUS_RETENTION_MS: i64 = 7 * 24 * 60 * 60 * 1000;

/// 一份日期快照的轻量摘要；`plan` 只关心正文是否存在，`list` 还会展示车次数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotSummary {
    pub service_date: String,
    pub train_count: usize,
    pub revision: i64,
}

/// 某服务日逐车状态的覆盖度；只统计已核验车次，不代表整日车次总数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceStatusCoverage {
    pub service_date: String,
    pub total: usize,
    pub running: usize,
    pub stopped: usize,
    pub unknown: usize,
    pub latest_checked_at: i64,
}

/// `prune` 实际删除的行数；被删快照日期由 `RetentionPlan` 给出。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PruneCounts {
    pub ledger_rows: usize,
    pub service_status_rows: usize,
    pub identity_rows: usize,
}

/// 读写 `snapshots.db` 中的按需同步账本。
///
/// 打开时统一走 `open_snapshots_db`，确保 v10 等旧库先完成 `user_version` 迁移。
pub struct SqliteSnapshotLedger {
    pub(super) conn: Connection,
}

// plan / list 目前只读；写入能力由测试先行覆盖，供后续同步执行入口接入。
#[cfg_attr(not(test), allow(dead_code))]
impl SqliteSnapshotLedger {
    pub fn open(path: &Path) -> Result<Self> {
        if !path.is_file() {
            bail!("找不到快照数据库：{}", path.display());
        }
        let conn = super::schema::open_snapshots_db(path)?;
        Ok(Self { conn })
    }

    pub fn list_snapshot_summaries(&self) -> Result<Vec<SnapshotSummary>> {
        let mut statement = self.conn.prepare(
            "SELECT service_date, train_count, revision FROM dated_snapshot \
             ORDER BY service_date",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(SnapshotSummary {
                service_date: row.get(0)?,
                train_count: row.get::<_, i64>(1)?.max(0) as usize,
                revision: row.get(2)?,
            })
        })?;
        let mut summaries = Vec::new();
        for row in rows {
            summaries.push(row?);
        }
        Ok(summaries)
    }

    pub fn list_snapshot_dates(&self) -> Result<Vec<String>> {
        let mut statement = self
            .conn
            .prepare("SELECT service_date FROM dated_snapshot ORDER BY service_date")?;
        let rows = statement.query_map([], |row| row.get(0))?;
        let mut dates = Vec::new();
        for row in rows {
            dates.push(row?);
        }
        Ok(dates)
    }

    pub fn snapshot_meta(&self, service_date: &str) -> Result<Option<SnapshotMeta>> {
        self.conn
            .query_row(
                "SELECT service_date, train_count, data_version, fetched_at, source,
                        revision, content_hash FROM dated_snapshot WHERE service_date = ?1",
                params![service_date],
                |row| {
                    Ok(SnapshotMeta {
                        service_date: row.get(0)?,
                        train_count: row.get::<_, i64>(1)?.max(0) as usize,
                        data_version: row.get(2)?,
                        fetched_at: row.get(3)?,
                        source: row.get(4)?,
                        revision: row.get(5)?,
                        content_hash: row.get(6)?,
                    })
                },
            )
            .optional()
            .context("读取快照元数据失败")
    }

    pub fn get_day(&self, service_date: &str) -> Result<Option<ServiceDayRow>> {
        self.conn
            .query_row(
                "SELECT service_date, status, source, data_version, train_count, \
                        fetched_at, error FROM service_day WHERE service_date = ?1",
                params![service_date],
                map_day,
            )
            .optional()
            .context("读取服务日账本失败")
    }

    pub fn list_days(&self) -> Result<Vec<ServiceDayRow>> {
        list_days_on(&self.conn)
    }

    pub fn get_job(&self, service_date: &str) -> Result<Option<RefreshJobRow>> {
        get_job_on(&self.conn, service_date)
    }

    pub fn list_jobs(&self) -> Result<Vec<RefreshJobRow>> {
        list_jobs_on(&self.conn)
    }

    /// 某服务日当前快照 revision 下的逐车状态覆盖度。
    pub fn service_status_coverage(&self, service_date: &str) -> Result<ServiceStatusCoverage> {
        let empty = ServiceStatusCoverage {
            service_date: service_date.to_string(),
            total: 0,
            running: 0,
            stopped: 0,
            unknown: 0,
            latest_checked_at: 0,
        };
        if !is_iso_date(service_date) {
            return Ok(empty);
        }
        let (total, running, stopped, unknown, latest) = self.conn.query_row(
            "SELECT
               COUNT(*),
               COALESCE(SUM(CASE WHEN status = ?1 THEN 1 ELSE 0 END), 0),
               COALESCE(SUM(CASE WHEN status = ?2 THEN 1 ELSE 0 END), 0),
               COALESCE(SUM(CASE WHEN status = ?3 THEN 1 ELSE 0 END), 0),
               COALESCE(MAX(s.checked_at), 0)
             FROM train_service_status s
             LEFT JOIN train_identity i
               ON i.train_code = s.train_code AND i.service_date = s.service_date
             WHERE s.service_date = ?4
               AND s.snapshot_revision = COALESCE(
                 (SELECT revision FROM dated_snapshot WHERE service_date = s.service_date), 0
               )
               AND (s.train_no = '' OR i.train_no IS NULL OR s.train_no = i.train_no)",
            params![
                RunStatus::Running.as_i64(),
                RunStatus::Stopped.as_i64(),
                RunStatus::Unknown.as_i64(),
                service_date
            ],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, i64>(4)?,
                ))
            },
        )?;
        Ok(ServiceStatusCoverage {
            service_date: service_date.to_string(),
            total: total.max(0) as usize,
            running: running.max(0) as usize,
            stopped: stopped.max(0) as usize,
            unknown: unknown.max(0) as usize,
            latest_checked_at: latest,
        })
    }

    /// 按乘车日窗口盘点；`has_file` 以 `dated_snapshot` 中是否存在正文为准。
    pub fn plan_entries(
        &self,
        window: &SnapshotWindow,
        now_ms: i64,
        ttl_ms: i64,
    ) -> Result<Vec<SnapshotPlanEntry>> {
        let days: HashMap<String, ServiceDayRow> = self
            .list_days()?
            .into_iter()
            .map(|day| (day.service_date.clone(), day))
            .collect();
        let jobs: HashMap<String, RefreshJobRow> = self
            .list_jobs()?
            .into_iter()
            .map(|job| (job.service_date.clone(), job))
            .collect();
        let files: HashSet<String> = self
            .list_snapshot_summaries()?
            .into_iter()
            .map(|summary| summary.service_date)
            .collect();
        Ok(plan_snapshot_dates(
            window,
            &days,
            &jobs,
            |service_date| files.contains(service_date),
            now_ms,
            ttl_ms,
        ))
    }

    pub fn save_day(&mut self, row: &ServiceDayRow) -> Result<()> {
        save_day_on(&self.conn, row)
    }

    /// 入队。已有任务正在执行或仍在退避期内时不重复入队，返回是否真的写入。
    pub fn enqueue(&mut self, service_date: &str, priority: i64, now_ms: i64) -> Result<bool> {
        self.enqueue_inner(service_date, priority, now_ms, false)
    }

    /// 强制入队。只跳过正在执行的任务，忽略失败退避。
    pub fn force_enqueue(
        &mut self,
        service_date: &str,
        priority: i64,
        now_ms: i64,
    ) -> Result<bool> {
        self.enqueue_inner(service_date, priority, now_ms, true)
    }

    fn enqueue_inner(
        &mut self,
        service_date: &str,
        priority: i64,
        now_ms: i64,
        force: bool,
    ) -> Result<bool> {
        let transaction = self.conn.transaction()?;
        let existing = get_job_on(&transaction, service_date)?;
        let running = existing
            .as_ref()
            .is_some_and(|job| job.state == RefreshJobState::Running);
        if running || (!force && !should_enqueue(existing.as_ref(), now_ms)) {
            transaction.commit()?;
            return Ok(false);
        }
        transaction.execute(
            "INSERT INTO refresh_job
               (kind, key, service_date, state, priority, attempts, not_before, created_at)
             VALUES (?1, ?2, ?3, 'pending', ?4, 0, 0, ?5)
             ON CONFLICT(kind, key) DO UPDATE SET
               state = 'pending',
               priority = excluded.priority,
               attempts = CASE WHEN ?6 THEN 0 ELSE attempts END,
               not_before = 0,
               last_error = '',
               started_at = '',
               finished_at = ''",
            params![
                JOB_KIND,
                service_date,
                service_date,
                priority,
                iso_at(now_ms)?,
                force
            ],
        )?;
        transaction.commit()?;
        Ok(true)
    }

    /// 取出到期任务并标记 running；同一进程内不会重复领取。
    pub fn claim_due(&mut self, limit: usize, now_ms: i64) -> Result<Vec<RefreshJobRow>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let transaction = self.conn.transaction()?;
        let jobs = {
            let mut statement = transaction.prepare(
                "SELECT service_date, state, priority, attempts, last_error, not_before, \
                        created_at, started_at, finished_at FROM refresh_job \
                 WHERE kind = ?1 AND state = 'pending' AND not_before <= ?2 \
                 ORDER BY priority DESC, service_date DESC LIMIT ?3",
            )?;
            let rows = statement.query_map(params![JOB_KIND, now_ms, limit as i64], map_job)?;
            let mut jobs = Vec::new();
            for row in rows {
                jobs.push(row?);
            }
            jobs
        };
        let started_at = iso_at(now_ms)?;
        for job in &jobs {
            transaction.execute(
                "UPDATE refresh_job SET state = 'running', started_at = ?1 \
                 WHERE kind = ?2 AND key = ?3 AND state = 'pending'",
                params![started_at, JOB_KIND, job.service_date],
            )?;
        }
        transaction.commit()?;
        Ok(jobs)
    }

    /// 一个服务日同步成功时，账本两行必须在同一事务里可见。
    pub fn record_day_success(&mut self, row: &ServiceDayRow, now_ms: i64) -> Result<()> {
        let transaction = self.conn.transaction()?;
        save_day_on(&transaction, row)?;
        finish_job_on(&transaction, &row.service_date, now_ms)?;
        transaction.commit()?;
        Ok(())
    }

    /// 失败时同样把“当日状态 + 重试计划”作为一个事务提交。
    pub fn record_day_failure(
        &mut self,
        row: &ServiceDayRow,
        message: &str,
        now_ms: i64,
        max_attempts: i64,
    ) -> Result<RefreshJobRow> {
        let transaction = self.conn.transaction()?;
        save_day_on(&transaction, row)?;
        let job = fail_job_on(
            &transaction,
            &row.service_date,
            row.status,
            message,
            now_ms,
            max_attempts,
        )?;
        transaction.commit()?;
        Ok(job)
    }

    /// 按保留计划删除快照、账本、过期逐车状态与车次身份；顺序对齐 TypeScript。
    pub fn prune(&mut self, plan: &RetentionPlan, now_ms: i64) -> Result<PruneCounts> {
        let transaction = self.conn.transaction()?;

        // 一份日期快照由正文、按站索引与逐车覆盖三部分组成，必须一起删除。
        for service_date in &plan.removed {
            if !is_iso_date(service_date) {
                continue;
            }
            transaction.execute(
                "DELETE FROM station_departure WHERE service_date = ?1",
                params![service_date],
            )?;
            transaction.execute(
                "DELETE FROM train_override WHERE service_date = ?1",
                params![service_date],
            )?;
            transaction.execute(
                "DELETE FROM dated_snapshot WHERE service_date = ?1",
                params![service_date],
            )?;
        }

        // 账本删除只跟随保留窗口与受保护日期，不受快照正文是否存在影响。
        let mut ledger_rows = 0;
        for day in list_days_on(&transaction)? {
            if plan.keeps_date(&day.service_date) {
                continue;
            }
            ledger_rows += transaction.execute(
                "DELETE FROM service_day WHERE service_date = ?1",
                params![day.service_date],
            )?;
        }
        for job in list_jobs_on(&transaction)? {
            if plan.keeps_date(&job.service_date) {
                continue;
            }
            ledger_rows += transaction.execute(
                "DELETE FROM refresh_job WHERE kind = ?1 AND key = ?2",
                params![JOB_KIND, job.service_date],
            )?;
        }

        let cutoff = now_ms.saturating_sub(SERVICE_STATUS_RETENTION_MS);
        let service_status_rows = transaction.execute(
            "DELETE FROM train_service_status WHERE checked_at < ?1",
            params![cutoff],
        )?;

        let mut identity_rows = 0;
        for service_date in &plan.removed {
            if !is_iso_date(service_date) {
                continue;
            }
            identity_rows += transaction.execute(
                "DELETE FROM train_identity WHERE service_date = ?1",
                params![service_date],
            )?;
        }

        transaction.commit()?;
        Ok(PruneCounts {
            ledger_rows,
            service_status_rows,
            identity_rows,
        })
    }

    /// 单事务提交暂存的快照正文、车次身份、逐车状态与可选账本。
    ///
    /// 顺序与 TypeScript `StagedSnapshotCommit.flush` 一致：正文 → 身份 →
    /// 状态 → 账本。任何一步失败都会回滚前面的写入。
    pub fn commit_staged(
        &mut self,
        staged: &mut StagedSnapshotCommit,
        now_ms: i64,
        day: Option<&ServiceDayRow>,
    ) -> Result<Option<SnapshotMeta>> {
        let service_date = staged.service_date().to_string();
        let draft = staged.take_snapshot();
        let identities = staged.take_identities();
        let statuses = staged.take_statuses();

        let transaction = self.conn.transaction()?;
        let mut meta = snapshot_meta_on(&transaction, &service_date)?;
        if let Some(draft) = draft {
            let train_nos = load_train_nos_on(&transaction, &service_date)?;
            let station_codes = load_station_codes_on(&transaction)?;
            let text = enrich_snapshot_identity(&draft.text, &train_nos, &station_codes);
            let fetched_at = if draft.fetched_at.is_empty() {
                iso_at(now_ms)?
            } else {
                draft.fetched_at
            };
            let content_hash = snapshot_content_hash(&text);
            let existing = transaction
                .query_row(
                    "SELECT text, content_hash FROM dated_snapshot WHERE service_date = ?1",
                    params![service_date],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                )
                .optional()?;
            let unchanged = existing.as_ref().is_some_and(|(stored_text, stored_hash)| {
                stored_hash == &content_hash && stored_text == &text
            });
            if unchanged {
                transaction.execute(
                    "UPDATE dated_snapshot
                        SET train_count = ?2, data_version = ?3, fetched_at = ?4, source = ?5
                      WHERE service_date = ?1",
                    params![
                        service_date,
                        draft.train_count as i64,
                        draft.data_version,
                        fetched_at,
                        draft.source
                    ],
                )?;
            } else {
                transaction.execute(
                    "INSERT INTO dated_snapshot (
                       service_date, text, train_count, data_version, fetched_at, source,
                       revision, content_hash
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, ?7)
                     ON CONFLICT(service_date) DO UPDATE SET
                       text = excluded.text,
                       train_count = excluded.train_count,
                       data_version = excluded.data_version,
                       fetched_at = excluded.fetched_at,
                       source = excluded.source,
                       revision = CASE
                         WHEN dated_snapshot.content_hash = excluded.content_hash
                           THEN dated_snapshot.revision
                         ELSE dated_snapshot.revision + 1
                       END,
                       content_hash = excluded.content_hash",
                    params![
                        service_date,
                        text,
                        draft.train_count as i64,
                        draft.data_version,
                        fetched_at,
                        draft.source,
                        content_hash
                    ],
                )?;
                meta = snapshot_meta_on(&transaction, &service_date)?;
                let revision = meta.as_ref().map_or(0, |meta| meta.revision);
                rebuild_schedules_on(
                    &transaction,
                    &service_date,
                    &text,
                    &station_codes,
                    &draft.data_version,
                    &draft.source,
                    revision,
                )?;
                rebuild_station_index_on(&transaction, &service_date, revision, &station_codes)?;
            }
            meta = snapshot_meta_on(&transaction, &service_date)?;
        }
        if !identities.is_empty() {
            let dates = write_identities_on(&transaction, &identities)?;
            for date in dates {
                reenrich_stored_snapshot_on(&transaction, &date)?;
            }
            meta = snapshot_meta_on(&transaction, &service_date)?;
        }
        if !statuses.is_empty() {
            write_statuses_on(&transaction, &statuses)?;
        }
        if let Some(day) = day {
            save_day_on(&transaction, day)?;
            finish_job_on(&transaction, &service_date, now_ms)?;
        }
        transaction.commit()?;
        Ok(meta)
    }
}

impl SnapshotSyncStore for SqliteSnapshotLedger {
    fn list_days(&self) -> Result<Vec<ServiceDayRow>, String> {
        SqliteSnapshotLedger::list_days(self).map_err(|error| error.to_string())
    }

    fn list_jobs(&self) -> Result<Vec<RefreshJobRow>, String> {
        SqliteSnapshotLedger::list_jobs(self).map_err(|error| error.to_string())
    }

    fn list_snapshot_dates(&self) -> Result<Vec<String>, String> {
        SqliteSnapshotLedger::list_snapshot_dates(self).map_err(|error| error.to_string())
    }

    fn snapshot_meta(&self, service_date: &str) -> Result<Option<SnapshotMeta>, String> {
        SqliteSnapshotLedger::snapshot_meta(self, service_date).map_err(|error| error.to_string())
    }

    fn enqueue(&mut self, service_date: &str, priority: i64, now_ms: i64) -> Result<bool, String> {
        SqliteSnapshotLedger::enqueue(self, service_date, priority, now_ms)
            .map_err(|error| error.to_string())
    }

    fn force_enqueue(
        &mut self,
        service_date: &str,
        priority: i64,
        now_ms: i64,
    ) -> Result<bool, String> {
        SqliteSnapshotLedger::force_enqueue(self, service_date, priority, now_ms)
            .map_err(|error| error.to_string())
    }

    fn claim_due(&mut self, limit: usize, now_ms: i64) -> Result<Vec<RefreshJobRow>, String> {
        SqliteSnapshotLedger::claim_due(self, limit, now_ms).map_err(|error| error.to_string())
    }

    fn record_day_success(&mut self, row: &ServiceDayRow, now_ms: i64) -> Result<(), String> {
        SqliteSnapshotLedger::record_day_success(self, row, now_ms)
            .map_err(|error| error.to_string())
    }

    fn commit_staged_day(
        &mut self,
        staged: &mut StagedSnapshotCommit,
        row: &ServiceDayRow,
        now_ms: i64,
    ) -> Result<Option<SnapshotMeta>, String> {
        SqliteSnapshotLedger::commit_staged(self, staged, now_ms, Some(row))
            .map_err(|error| error.to_string())
    }

    fn record_day_failure(
        &mut self,
        row: &ServiceDayRow,
        message: &str,
        now_ms: i64,
        max_attempts: i64,
    ) -> Result<RefreshJobRow, String> {
        SqliteSnapshotLedger::record_day_failure(self, row, message, now_ms, max_attempts)
            .map_err(|error| error.to_string())
    }
}

impl TrainStopStore for SqliteSnapshotLedger {
    fn has_snapshot(&self, service_date: &str) -> bool {
        if !is_iso_date(service_date) {
            return false;
        }
        self.conn
            .query_row(
                "SELECT 1 FROM dated_snapshot WHERE service_date = ?1 LIMIT 1",
                params![service_date],
                |_| Ok(()),
            )
            .optional()
            .ok()
            .flatten()
            .is_some()
    }

    fn snapshot_text(&self, service_date: &str) -> Result<Option<String>, String> {
        if !is_iso_date(service_date) {
            return Ok(None);
        }
        let text = self
            .conn
            .query_row(
                "SELECT text FROM dated_snapshot WHERE service_date = ?1",
                params![service_date],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|error| format!("读取快照正文失败：{error}"))?;
        match text {
            Some(text) => merge_overrides_on(&self.conn, service_date, &text).map(Some),
            None => Ok(None),
        }
    }

    fn read_train_no(&self, service_date: &str, train_code: &str) -> Option<String> {
        let code = base_code(train_code);
        if code.is_empty() || !is_iso_date(service_date) {
            return None;
        }
        self.conn
            .query_row(
                "SELECT train_no FROM train_identity
                 WHERE train_code = ?1 AND service_date = ?2",
                params![code, service_date],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .ok()
            .flatten()
            .filter(|train_no| !train_no.trim().is_empty())
    }

    fn write_train_override(&mut self, record: TrainStopOverride<'_>) -> Result<i64, String> {
        if !is_iso_date(record.service_date) {
            return Err(format!("服务日不合法：{}", record.service_date));
        }
        let code = base_code(record.train_code);
        if code.is_empty() {
            return Err("覆盖缺少车次".to_string());
        }
        let text = normalize_train_block(&record.text);
        if text.is_empty() {
            return Err(format!("覆盖缺少正文：{code}"));
        }
        if text.split('\n').count() < 3 {
            return Err(format!("覆盖至少需要车次行与两个停站：{code}"));
        }

        let transaction = self
            .conn
            .transaction()
            .map_err(|error| format!("开始覆盖事务失败：{error}"))?;
        let existing = transaction
            .query_row(
                "SELECT train_no, text, source, source_priority, revision
                 FROM train_override WHERE service_date = ?1 AND train_code = ?2",
                params![record.service_date, code],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, i64>(4)?,
                    ))
                },
            )
            .optional()
            .map_err(|error| format!("读取车次覆盖失败：{error}"))?;

        let train_no = if record.train_no.trim().is_empty() {
            existing
                .as_ref()
                .map_or("", |row| row.0.as_str())
                .to_string()
        } else {
            record.train_no.trim().to_string()
        };
        let source = if record.source.trim().is_empty() {
            existing
                .as_ref()
                .map_or("", |row| row.2.as_str())
                .to_string()
        } else {
            record.source.to_string()
        };
        let source_priority = if record.source_priority == 0 {
            existing.as_ref().map_or(0, |row| row.3)
        } else {
            record.source_priority
        };

        let revision = match &existing {
            None => 1,
            Some((_, previous, _, _, revision)) => {
                let changed = normalize_train_block(previous) != text;
                if changed { revision + 1 } else { *revision }
            }
        };
        if existing.is_none() {
            transaction
                .execute(
                    "INSERT INTO train_override (
                       service_date, train_code, train_no, text,
                       source, source_priority, checked_at, revision
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1)",
                    params![
                        record.service_date,
                        code,
                        train_no,
                        text,
                        source,
                        source_priority,
                        record.checked_at
                    ],
                )
                .map_err(|error| format!("写入车次覆盖失败：{error}"))?;
        } else {
            transaction
                .execute(
                    "UPDATE train_override
                     SET train_no = ?1, text = ?2, source = ?3, source_priority = ?4,
                         checked_at = ?5, revision = ?6
                     WHERE service_date = ?7 AND train_code = ?8",
                    params![
                        train_no,
                        text,
                        source,
                        source_priority,
                        record.checked_at,
                        revision,
                        record.service_date,
                        code
                    ],
                )
                .map_err(|error| format!("更新车次覆盖失败：{error}"))?;
        }

        let snapshot = transaction
            .query_row(
                "SELECT revision, text, data_version, source FROM dated_snapshot
                 WHERE service_date = ?1",
                params![record.service_date],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                    ))
                },
            )
            .optional()
            .map_err(|error| format!("读取快照元数据失败：{error}"))?;
        if let Some((snapshot_revision, snapshot_text, data_version, snapshot_source)) = snapshot {
            let station_codes =
                load_station_codes_on(&transaction).map_err(|error| error.to_string())?;
            rebuild_schedules_on(
                &transaction,
                record.service_date,
                &snapshot_text,
                &station_codes,
                &data_version,
                &snapshot_source,
                snapshot_revision,
            )
            .map_err(|error| error.to_string())?;
            if record.rebuild_index {
                rebuild_station_index_on(
                    &transaction,
                    record.service_date,
                    snapshot_revision,
                    &station_codes,
                )
                .map_err(|error| error.to_string())?;
            }
        }
        transaction
            .commit()
            .map_err(|error| format!("提交车次覆盖失败：{error}"))?;
        Ok(revision)
    }

    fn rebuild_station_index(&mut self, service_date: &str) -> Result<(), String> {
        if !is_iso_date(service_date) {
            return Err(format!("服务日不合法：{service_date}"));
        }
        let transaction = self
            .conn
            .transaction()
            .map_err(|error| format!("开始索引事务失败：{error}"))?;
        let snapshot = transaction
            .query_row(
                "SELECT revision, text, data_version, source FROM dated_snapshot
                 WHERE service_date = ?1",
                params![service_date],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                    ))
                },
            )
            .optional()
            .map_err(|error| format!("读取快照元数据失败：{error}"))?;
        if let Some((revision, text, data_version, source)) = snapshot {
            let station_codes =
                load_station_codes_on(&transaction).map_err(|error| error.to_string())?;
            rebuild_schedules_on(
                &transaction,
                service_date,
                &text,
                &station_codes,
                &data_version,
                &source,
                revision,
            )
            .map_err(|error| error.to_string())?;
            rebuild_station_index_on(&transaction, service_date, revision, &station_codes)
                .map_err(|error| error.to_string())?;
        }
        transaction
            .commit()
            .map_err(|error| format!("提交索引事务失败：{error}"))
    }
}
