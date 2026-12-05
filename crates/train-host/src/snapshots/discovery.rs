//! 发现观测、换乘效果与上游缓存。

use std::path::Path;

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params, params_from_iter};
use serde::{Deserialize, Serialize};
use train_core::{
    DiscoverCandidate, DiscoveryAuditDelta, DiscoveryCache, DiscoveryPlanEffectDelta, is_iso_date,
};

/// 按查询补全的观测聚合行；字段与 TypeScript `DiscoveryAuditRecord` 对齐。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiscoveryAuditRecord {
    pub service_date: String,
    pub from_station: String,
    pub to_station: String,
    pub source: String,
    pub runs: i64,
    pub cached_runs: i64,
    pub queried: i64,
    pub candidates: i64,
    pub missing: i64,
    pub attempted: i64,
    pub created: i64,
    pub updated: i64,
    pub unchanged: i64,
    pub skipped: i64,
    pub skip_no_train_no: i64,
    pub skip_not_in_sequence: i64,
    pub skip_sparse_stops: i64,
    pub skip_other: i64,
    pub failed: i64,
    pub request_failures: i64,
    pub budget_skipped: i64,
    pub last_remaining: i64,
    pub last_at: String,
}

/// 换乘段重查的效果聚合行。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiscoveryPlanEffectRecord {
    pub service_date: String,
    pub from_station: String,
    pub to_station: String,
    pub runs: i64,
    pub plans_before: i64,
    pub plans_after: i64,
    pub plans_added: i64,
    pub improved_runs: i64,
    pub unchanged_runs: i64,
    pub last_at: String,
}

#[derive(Debug, Clone, Default)]
pub struct DiscoveryStatsFilter {
    pub from: Option<String>,
    pub to: Option<String>,
    pub station: Option<String>,
}

/// 只读发现观测；筛选条件非法时与 TypeScript 一样返回空集合。
pub struct SqliteDiscoveryStatsStore {
    pub(super) conn: Connection,
}

impl SqliteDiscoveryStatsStore {
    pub fn open(path: &Path) -> Result<Self> {
        if !path.is_file() {
            bail!("找不到快照数据库：{}", path.display());
        }
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .with_context(|| format!("打开快照数据库失败：{}", path.display()))?;
        Ok(Self { conn })
    }

    pub fn open_writable(path: &Path) -> Result<Self> {
        if !path.is_file() {
            bail!("找不到快照数据库：{}", path.display());
        }
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)
            .with_context(|| format!("打开快照数据库失败：{}", path.display()))?;
        Ok(Self { conn })
    }

    pub fn record_plan_effect(&self, delta: &DiscoveryPlanEffectDelta) -> Result<()> {
        if !is_iso_date(&delta.service_date)
            || delta.from_station.is_empty()
            || delta.to_station.is_empty()
        {
            return Ok(());
        }
        let before = count(delta.plans_before as i64);
        let after = count(delta.plans_after as i64);
        let added = after.saturating_sub(before);
        self.conn.execute(
            "INSERT INTO discovery_plan_effect (
               service_date, from_station, to_station,
               runs, plans_before, plans_after, plans_added,
               improved_runs, unchanged_runs, last_at
             ) VALUES (?1, ?2, ?3, 1, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(service_date, from_station, to_station) DO UPDATE SET
               runs = discovery_plan_effect.runs + 1,
               plans_before = discovery_plan_effect.plans_before + excluded.plans_before,
               plans_after = discovery_plan_effect.plans_after + excluded.plans_after,
               plans_added = discovery_plan_effect.plans_added + excluded.plans_added,
               improved_runs = discovery_plan_effect.improved_runs + excluded.improved_runs,
               unchanged_runs = discovery_plan_effect.unchanged_runs + excluded.unchanged_runs,
               last_at = excluded.last_at",
            params![
                delta.service_date,
                delta.from_station,
                delta.to_station,
                before,
                after,
                added,
                if added > 0 { 1 } else { 0 },
                if added > 0 { 0 } else { 1 },
                delta.at,
            ],
        )?;
        Ok(())
    }

    pub fn list(&self, filter: &DiscoveryStatsFilter) -> Result<Vec<DiscoveryAuditRecord>> {
        let Some((sql, values)) = discovery_where(filter) else {
            return Ok(Vec::new());
        };
        let mut statement = self.conn.prepare(&format!(
            "SELECT * FROM discovery_audit {sql}
             ORDER BY service_date, from_station, to_station, source"
        ))?;
        let rows = statement.query_map(params_from_iter(values), |row| {
            Ok(DiscoveryAuditRecord {
                service_date: row.get("service_date")?,
                from_station: row.get("from_station")?,
                to_station: row.get("to_station")?,
                source: row.get("source")?,
                runs: count_of(row, "runs")?,
                cached_runs: count_of(row, "cached_runs")?,
                queried: count_of(row, "queried")?,
                candidates: count_of(row, "candidates")?,
                missing: count_of(row, "missing")?,
                attempted: count_of(row, "attempted")?,
                created: count_of(row, "created")?,
                updated: count_of(row, "updated")?,
                unchanged: count_of(row, "unchanged")?,
                skipped: count_of(row, "skipped")?,
                skip_no_train_no: count_of(row, "skip_no_train_no")?,
                skip_not_in_sequence: count_of(row, "skip_not_in_sequence")?,
                skip_sparse_stops: count_of(row, "skip_sparse_stops")?,
                skip_other: count_of(row, "skip_other")?,
                failed: count_of(row, "failed")?,
                request_failures: count_of(row, "request_failures")?,
                budget_skipped: count_of(row, "budget_skipped")?,
                last_remaining: count_of(row, "last_remaining")?,
                last_at: row.get::<_, String>("last_at").unwrap_or_default(),
            })
        })?;
        let mut records = Vec::new();
        for row in rows {
            records.push(row?);
        }
        Ok(records)
    }

    pub fn list_plan_effects(
        &self,
        filter: &DiscoveryStatsFilter,
    ) -> Result<Vec<DiscoveryPlanEffectRecord>> {
        let Some((sql, values)) = discovery_where(filter) else {
            return Ok(Vec::new());
        };
        let mut statement = self.conn.prepare(&format!(
            "SELECT * FROM discovery_plan_effect {sql}
             ORDER BY service_date, from_station, to_station"
        ))?;
        let rows = statement.query_map(params_from_iter(values), |row| {
            Ok(DiscoveryPlanEffectRecord {
                service_date: row.get("service_date")?,
                from_station: row.get("from_station")?,
                to_station: row.get("to_station")?,
                runs: count_of(row, "runs")?,
                plans_before: count_of(row, "plans_before")?,
                plans_after: count_of(row, "plans_after")?,
                plans_added: count_of(row, "plans_added")?,
                improved_runs: count_of(row, "improved_runs")?,
                unchanged_runs: count_of(row, "unchanged_runs")?,
                last_at: row.get::<_, String>("last_at").unwrap_or_default(),
            })
        })?;
        let mut records = Vec::new();
        for row in rows {
            records.push(row?);
        }
        Ok(records)
    }
}

impl train_core::DiscoveryStatsSink for SqliteDiscoveryStatsStore {
    fn record(&mut self, delta: &DiscoveryAuditDelta) -> Result<(), String> {
        if !is_iso_date(&delta.service_date)
            || delta.from_station.is_empty()
            || delta.to_station.is_empty()
        {
            return Ok(());
        }
        let source = if delta.source.trim().is_empty() {
            train_core::DISCOVERY_AUDIT_SOURCE
        } else {
            delta.source.as_str()
        };
        self.conn
            .execute(
                "INSERT INTO discovery_audit (
                   service_date, from_station, to_station, source,
                   runs, cached_runs, queried, candidates, missing, attempted,
                   created, updated, unchanged, skipped,
                   skip_no_train_no, skip_not_in_sequence, skip_sparse_stops, skip_other,
                   failed, request_failures, budget_skipped, last_remaining, last_at
                 ) VALUES (
                   ?1, ?2, ?3, ?4, 1, ?5, ?6, ?7, ?8, ?9,
                   ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
                   ?18, ?19, ?20, ?21, ?22
                 )
                 ON CONFLICT(service_date, from_station, to_station, source) DO UPDATE SET
                   runs = discovery_audit.runs + 1,
                   cached_runs = discovery_audit.cached_runs + excluded.cached_runs,
                   queried = discovery_audit.queried + excluded.queried,
                   candidates = discovery_audit.candidates + excluded.candidates,
                   missing = discovery_audit.missing + excluded.missing,
                   attempted = discovery_audit.attempted + excluded.attempted,
                   created = discovery_audit.created + excluded.created,
                   updated = discovery_audit.updated + excluded.updated,
                   unchanged = discovery_audit.unchanged + excluded.unchanged,
                   skipped = discovery_audit.skipped + excluded.skipped,
                   skip_no_train_no = discovery_audit.skip_no_train_no + excluded.skip_no_train_no,
                   skip_not_in_sequence =
                     discovery_audit.skip_not_in_sequence + excluded.skip_not_in_sequence,
                   skip_sparse_stops = discovery_audit.skip_sparse_stops + excluded.skip_sparse_stops,
                   skip_other = discovery_audit.skip_other + excluded.skip_other,
                   failed = discovery_audit.failed + excluded.failed,
                   request_failures =
                     discovery_audit.request_failures + excluded.request_failures,
                   budget_skipped = discovery_audit.budget_skipped + excluded.budget_skipped,
                   last_remaining = excluded.last_remaining,
                   last_at = excluded.last_at",
                params![
                    delta.service_date,
                    delta.from_station,
                    delta.to_station,
                    source,
                    if delta.cached { 1 } else { 0 },
                    count(delta.queried as i64),
                    count(delta.candidates as i64),
                    count(delta.missing as i64),
                    count(delta.attempted as i64),
                    count(delta.created as i64),
                    count(delta.updated as i64),
                    count(delta.unchanged as i64),
                    count(delta.skipped as i64),
                    count(delta.skip_no_train_no as i64),
                    count(delta.skip_not_in_sequence as i64),
                    count(delta.skip_sparse_stops as i64),
                    count(delta.skip_other as i64),
                    count(delta.failed as i64),
                    if delta.request_failed { 1 } else { 0 },
                    count(delta.budget_skipped as i64),
                    count(delta.remaining as i64),
                    delta.at,
                ],
            )
            .map_err(|error| format!("写入发现统计失败：{error}"))?;
        Ok(())
    }
}

fn count_of(row: &rusqlite::Row<'_>, column: &str) -> rusqlite::Result<i64> {
    Ok(row.get::<_, Option<i64>>(column)?.unwrap_or(0).max(0))
}

fn count(value: i64) -> i64 {
    value.max(0)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CachedCandidate {
    #[serde(default)]
    code: String,
    #[serde(default)]
    train_no: String,
    #[serde(default)]
    from: String,
    #[serde(default)]
    to: String,
}

impl From<DiscoverCandidate> for CachedCandidate {
    fn from(candidate: DiscoverCandidate) -> Self {
        Self {
            code: candidate.code,
            train_no: candidate.train_no,
            from: candidate.from,
            to: candidate.to,
        }
    }
}

impl From<CachedCandidate> for DiscoverCandidate {
    fn from(candidate: CachedCandidate) -> Self {
        Self {
            code: candidate.code.trim().to_string(),
            train_no: candidate.train_no,
            from: candidate.from,
            to: candidate.to,
        }
    }
}

/// `upstream_cache` 中的车站大屏候选缓存；过期或损坏的条目视为未命中。
pub struct SqliteJsonCache {
    pub(super) conn: Connection,
    pub(super) now_ms: i64,
}

impl SqliteJsonCache {
    pub fn open(path: &Path, now_ms: i64) -> Result<Self> {
        if !path.is_file() {
            bail!("找不到快照数据库：{}", path.display());
        }
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)
            .with_context(|| format!("打开快照数据库失败：{}", path.display()))?;
        Ok(Self { conn, now_ms })
    }

    fn delete(&self, namespace: &str, key: &str) -> rusqlite::Result<()> {
        self.conn.execute(
            "DELETE FROM upstream_cache WHERE namespace = ?1 AND key = ?2",
            params![namespace, key],
        )?;
        Ok(())
    }
}

impl DiscoveryCache for SqliteJsonCache {
    fn get(&mut self, namespace: &str, key: &str) -> Option<Vec<DiscoverCandidate>> {
        let row = self
            .conn
            .query_row(
                "SELECT value, expires_at FROM upstream_cache
                 WHERE namespace = ?1 AND key = ?2",
                params![namespace, key],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
            )
            .optional()
            .ok()
            .flatten();
        let (value, expires_at) = row?;
        if expires_at <= self.now_ms {
            let _ = self.delete(namespace, key);
            return None;
        }
        let Ok(cached) = serde_json::from_str::<Vec<CachedCandidate>>(&value) else {
            let _ = self.delete(namespace, key);
            return None;
        };
        Some(
            cached
                .into_iter()
                .filter_map(|entry| {
                    let candidate = DiscoverCandidate::from(entry);
                    (!candidate.code.is_empty()).then_some(candidate)
                })
                .collect(),
        )
    }

    fn set(&mut self, namespace: &str, key: &str, candidates: Vec<DiscoverCandidate>, ttl_ms: u64) {
        let expires_at = self
            .now_ms
            .saturating_add(i64::try_from(ttl_ms).unwrap_or(i64::MAX));
        let values: Vec<CachedCandidate> = candidates.into_iter().map(Into::into).collect();
        let Ok(value) = serde_json::to_string(&values) else {
            return;
        };
        let Ok(transaction) = self.conn.transaction() else {
            return;
        };
        let result = transaction
            .execute(
                "DELETE FROM upstream_cache WHERE expires_at <= ?1",
                params![self.now_ms],
            )
            .and_then(|_| {
                transaction.execute(
                    "INSERT INTO upstream_cache (namespace, key, value, fetched_at, expires_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT(namespace, key) DO UPDATE SET
                       value = excluded.value,
                       fetched_at = excluded.fetched_at,
                       expires_at = excluded.expires_at",
                    params![namespace, key, value, self.now_ms, expires_at],
                )
            });
        if result.is_ok() {
            let _ = transaction.commit();
        }
    }
}

/// 返回 SQL 片段与参数；非法日期或倒置区间与 TypeScript 一样视为不可查询。
fn discovery_where(filter: &DiscoveryStatsFilter) -> Option<(String, Vec<String>)> {
    if filter
        .from
        .as_deref()
        .is_some_and(|from| !is_iso_date(from))
        || filter.to.as_deref().is_some_and(|to| !is_iso_date(to))
        || matches!((&filter.from, &filter.to), (Some(from), Some(to)) if from > to)
    {
        return None;
    }
    let mut clauses = Vec::new();
    let mut values = Vec::new();
    if let Some(from) = &filter.from {
        clauses.push("service_date >= ?".to_string());
        values.push(from.clone());
    }
    if let Some(to) = &filter.to {
        clauses.push("service_date <= ?".to_string());
        values.push(to.clone());
    }
    if let Some(station) = filter.station.as_deref()
        && !station.trim().is_empty()
    {
        clauses.push("(from_station = ? OR to_station = ?)".to_string());
        values.push(station.trim().to_string());
        values.push(station.trim().to_string());
    }
    let sql = if clauses.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", clauses.join(" AND "))
    };
    Some((sql, values))
}
