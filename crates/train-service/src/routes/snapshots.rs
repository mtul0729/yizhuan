//! `GET /api/snapshots`、`GET /api/snapshots/window` 与
//! `GET /api/snapshots/nearest`。

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use train_core::{
    DEFAULT_SNAPSHOT_TTL_MS, RefreshJobRow, ServiceDayRow, SnapshotPlanEntry, SnapshotSyncReport,
    SnapshotWindow, is_iso_date, snapshot_window,
};
use train_host::snapshots::{
    ServiceStatusCoverage, SnapshotReadError, SnapshotSummary, SqliteIdentityStore,
    SqliteSnapshotLedger, WindowQuery, open_snapshots_db, read_nearest, read_window,
    resolve_snapshot_db,
};

use super::{Ctx, api_error, error_response};
use crate::http::{self, HttpError};
use crate::snapshot_runner::SnapshotSyncRequest;

const DEFAULT_SNAPSHOT_BUDGET: i32 = 2;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PlanResponse {
    travel_date: String,
    start: String,
    end: String,
    days: i32,
    dates: Vec<String>,
    entries: Vec<PlanEntryDto>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PlanEntryDto {
    service_date: String,
    state: &'static str,
    train_count: usize,
    fetched_at: String,
    attempts: i64,
    not_before: i64,
    error: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SyncReportDto {
    travel_date: String,
    window: SyncWindowDto,
    budget: usize,
    refreshed: Vec<String>,
    failed: Vec<SyncFailureDto>,
    skipped: Vec<String>,
    remaining: usize,
    identities: usize,
    entries: Vec<PlanEntryDto>,
}

#[derive(Serialize)]
struct SyncWindowDto {
    start: String,
    end: String,
    dates: Vec<String>,
    entries: Vec<PlanEntryDto>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SyncFailureDto {
    service_date: String,
    status: &'static str,
    message: String,
}

impl From<SnapshotSyncReport> for SyncReportDto {
    fn from(report: SnapshotSyncReport) -> Self {
        Self {
            travel_date: report.travel_date,
            window: SyncWindowDto {
                start: report.window.window.start,
                end: report.window.window.end,
                dates: report.window.window.dates,
                entries: report
                    .window
                    .entries
                    .into_iter()
                    .map(PlanEntryDto::from)
                    .collect(),
            },
            budget: report.budget,
            refreshed: report.refreshed,
            failed: report
                .failed
                .into_iter()
                .map(|failure| SyncFailureDto {
                    service_date: failure.service_date,
                    status: failure.status.as_str(),
                    message: failure.message,
                })
                .collect(),
            skipped: report.skipped,
            remaining: report.remaining,
            identities: report.identities,
            entries: report.entries.into_iter().map(PlanEntryDto::from).collect(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InventoryResponse {
    generated_at: String,
    snapshots: Vec<InventorySnapshotDto>,
    days: Vec<ServiceDayDto>,
    jobs: Vec<RefreshJobDto>,
    service_status: Vec<CoverageDto>,
    identity: IdentityInventoryDto,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InventorySnapshotDto {
    service_date: String,
    train_count: usize,
    revision: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ServiceDayDto {
    service_date: String,
    status: &'static str,
    source: String,
    data_version: String,
    train_count: usize,
    fetched_at: String,
    error: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RefreshJobDto {
    service_date: String,
    state: &'static str,
    priority: i64,
    attempts: i64,
    last_error: String,
    not_before: i64,
    created_at: String,
    started_at: String,
    finished_at: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CoverageDto {
    service_date: String,
    total: usize,
    running: usize,
    stopped: usize,
    unknown: usize,
    latest_checked_at: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct IdentityInventoryDto {
    station_codes: usize,
    trains: Vec<IdentityTrainDto>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct IdentityTrainDto {
    service_date: String,
    count: usize,
}

impl From<SnapshotPlanEntry> for PlanEntryDto {
    fn from(entry: SnapshotPlanEntry) -> Self {
        Self {
            service_date: entry.service_date,
            state: entry.state.as_str(),
            train_count: entry.train_count,
            fetched_at: entry.fetched_at,
            attempts: entry.attempts,
            not_before: entry.not_before,
            error: entry.error,
        }
    }
}

impl From<SnapshotSummary> for InventorySnapshotDto {
    fn from(summary: SnapshotSummary) -> Self {
        Self {
            service_date: summary.service_date,
            train_count: summary.train_count,
            revision: summary.revision,
        }
    }
}

impl From<ServiceDayRow> for ServiceDayDto {
    fn from(row: ServiceDayRow) -> Self {
        Self {
            service_date: row.service_date,
            status: row.status.as_str(),
            source: row.source,
            data_version: row.data_version,
            train_count: row.train_count,
            fetched_at: row.fetched_at,
            error: row.error,
        }
    }
}

impl From<RefreshJobRow> for RefreshJobDto {
    fn from(row: RefreshJobRow) -> Self {
        Self {
            service_date: row.service_date,
            state: row.state.as_str(),
            priority: row.priority,
            attempts: row.attempts,
            last_error: row.last_error,
            not_before: row.not_before,
            created_at: row.created_at,
            started_at: row.started_at,
            finished_at: row.finished_at,
        }
    }
}

impl From<ServiceStatusCoverage> for CoverageDto {
    fn from(coverage: ServiceStatusCoverage) -> Self {
        Self {
            service_date: coverage.service_date,
            total: coverage.total,
            running: coverage.running,
            stopped: coverage.stopped,
            unknown: coverage.unknown,
            latest_checked_at: coverage.latest_checked_at,
        }
    }
}

pub(crate) async fn list(ctx: &Ctx<'_>) -> Response {
    let date = ctx.query.trimmed("date");
    if date.is_empty() {
        return inventory(&ctx.state.options.data_dir).await;
    }
    if !is_iso_date(&date) {
        return api_error(HttpError::bad_request("date 需要 YYYY-MM-DD"));
    }
    let days = match integer_param(ctx.query.get("days"), "days", 4, 0, 14) {
        Ok(days) => days,
        Err(error) => return api_error(error),
    };
    let data_dir = ctx.state.options.data_dir.clone();
    let result = tokio::task::spawn_blocking(move || {
        let path = resolve_snapshot_db(&data_dir, None);
        open_snapshots_db(&path)?;
        let ledger = SqliteSnapshotLedger::open(&path)?;
        let window = snapshot_window(&date, days);
        let entries = ledger.plan_entries(&window, now_millis(), DEFAULT_SNAPSHOT_TTL_MS)?;
        Ok::<_, anyhow::Error>(plan_response(window, entries))
    })
    .await;
    match result {
        Ok(Ok(response)) => http::ok(&response),
        Ok(Err(error)) => error_response(error, "snapshots"),
        Err(error) => error_response(anyhow::Error::new(error), "snapshots"),
    }
}

async fn inventory(data_dir: &Path) -> Response {
    let data_dir = data_dir.to_path_buf();
    let result = tokio::task::spawn_blocking(move || {
        let path = resolve_snapshot_db(&data_dir, None);
        open_snapshots_db(&path)?;
        let ledger = SqliteSnapshotLedger::open(&path)?;
        let identity = SqliteIdentityStore::open(&path)?;
        let summaries = ledger.list_snapshot_summaries()?;
        let days = ledger.list_days()?;
        let jobs = ledger.list_jobs()?;
        let mut service_status = Vec::with_capacity(summaries.len());
        let mut trains = Vec::with_capacity(summaries.len());
        for summary in &summaries {
            service_status.push(CoverageDto::from(
                ledger.service_status_coverage(&summary.service_date)?,
            ));
            trains.push(IdentityTrainDto {
                service_date: summary.service_date.clone(),
                count: identity.train_count(&summary.service_date)?,
            });
        }
        Ok::<_, anyhow::Error>(InventoryResponse {
            generated_at: format!("{:.3}", jiff::Timestamp::now()),
            snapshots: summaries
                .into_iter()
                .map(InventorySnapshotDto::from)
                .collect(),
            days: days.into_iter().map(ServiceDayDto::from).collect(),
            jobs: jobs.into_iter().map(RefreshJobDto::from).collect(),
            service_status,
            identity: IdentityInventoryDto {
                station_codes: identity.station_count()?,
                trains,
            },
        })
    })
    .await;
    match result {
        Ok(Ok(response)) => http::ok(&response),
        Ok(Err(error)) => error_response(error, "snapshots"),
        Err(error) => error_response(anyhow::Error::new(error), "snapshots"),
    }
}

pub(crate) async fn window(ctx: &Ctx<'_>) -> Response {
    let raw_from = ctx.query.trimmed("from");
    let raw_to = ctx.query.trimmed("to");
    let query = if !raw_from.is_empty() || !raw_to.is_empty() {
        WindowQuery::Range {
            from: raw_from,
            to: raw_to,
        }
    } else {
        let date = ctx.query.trimmed("date");
        let days = match integer_param(ctx.query.get("days"), "days", 4, 0, 14) {
            Ok(days) => days,
            Err(error) => return api_error(error),
        };
        WindowQuery::Around { date, days }
    };
    let data_dir = ctx.state.options.data_dir.clone();
    let result = tokio::task::spawn_blocking(move || read_window(&data_dir, query)).await;
    match result {
        Ok(Ok(view)) => http::ok(&view),
        Ok(Err(error)) => snapshot_read_error(error),
        Err(error) => error_response(anyhow::Error::new(error), "snapshots"),
    }
}

pub(crate) async fn nearest(ctx: &Ctx<'_>) -> Response {
    let date = ctx.query.trimmed("date");
    let data_dir = ctx.state.options.data_dir.clone();
    let result = tokio::task::spawn_blocking(move || read_nearest(&data_dir, &date)).await;
    match result {
        Ok(Ok(view)) => http::ok(&view),
        Ok(Err(error)) => snapshot_read_error(error),
        Err(error) => error_response(anyhow::Error::new(error), "snapshots"),
    }
}

fn snapshot_read_error(error: SnapshotReadError) -> Response {
    match error {
        SnapshotReadError::InvalidInput(message) => api_error(HttpError::bad_request(message)),
        SnapshotReadError::Failure(message) => {
            error_response(anyhow::Error::msg(message), "snapshots")
        }
    }
}

/// `POST /api/snapshots/sync`：校验参数、拒绝并发，再交给可注入的执行器。
pub(crate) async fn sync(ctx: &Ctx<'_>) -> Response {
    if !http::same_origin(ctx.headers) {
        return api_error(HttpError::forbidden("只接受同源请求"));
    }
    if !ctx.state.snapshot_write {
        return api_error(HttpError::forbidden("快照同步接口未启用"));
    }
    let travel_date = ctx.query.trimmed("date");
    if !is_iso_date(&travel_date) {
        return api_error(HttpError::bad_request("date 需要 YYYY-MM-DD"));
    }
    let days = match integer_param(ctx.query.get("days"), "days", 4, 0, 14) {
        Ok(days) => days,
        Err(error) => return api_error(error),
    };
    let budget = match integer_param(
        ctx.query.get("budget"),
        "budget",
        DEFAULT_SNAPSHOT_BUDGET,
        0,
        16,
    ) {
        Ok(budget) => budget,
        Err(error) => return api_error(error),
    };
    if ctx
        .state
        .snapshot_sync_busy
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return api_error(HttpError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "已有同步任务在执行",
        ));
    }
    let _busy = SyncBusyGuard(&ctx.state.snapshot_sync_busy);
    let runner = ctx.state.snapshot_sync.clone();
    let request = SnapshotSyncRequest {
        travel_date,
        days,
        budget: budget as usize,
        now_ms: now_millis(),
    };
    match tokio::task::spawn_blocking(move || runner.sync(&request)).await {
        Ok(Ok(report)) => http::ok(&SyncReportDto::from(report)),
        Ok(Err(message)) => sync_error(message),
        Err(error) => sync_error(format!("同步任务失败：{error}")),
    }
}

fn sync_error(message: String) -> Response {
    http::json(
        StatusCode::INTERNAL_SERVER_ERROR,
        &serde_json::json!({ "error": format!("快照同步失败：{message}") }),
    )
}

struct SyncBusyGuard<'a>(&'a AtomicBool);

impl Drop for SyncBusyGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// 与 TypeScript `integerParam` 一致：空值取默认，其余必须是范围内整数。
fn integer_param(
    raw: &str,
    name: &str,
    fallback: i32,
    min: i32,
    max: i32,
) -> Result<i32, HttpError> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(fallback);
    }
    let value = parse_js_number(raw);
    if !value.is_finite() || value.fract() != 0.0 || value < min as f64 || value > max as f64 {
        return Err(HttpError::bad_request(format!(
            "--{name} 需要在 {min}–{max} 之间，收到 {raw}"
        )));
    }
    Ok(value as i32)
}

fn parse_js_number(text: &str) -> f64 {
    let (radix, digits) =
        if let Some(rest) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
            (16, rest)
        } else if let Some(rest) = text.strip_prefix("0b").or_else(|| text.strip_prefix("0B")) {
            (2, rest)
        } else if let Some(rest) = text.strip_prefix("0o").or_else(|| text.strip_prefix("0O")) {
            (8, rest)
        } else {
            return text.parse::<f64>().unwrap_or(f64::NAN);
        };
    i64::from_str_radix(digits, radix)
        .map(|value| value as f64)
        .unwrap_or(f64::NAN)
}

fn plan_response(window: SnapshotWindow, entries: Vec<SnapshotPlanEntry>) -> PlanResponse {
    PlanResponse {
        travel_date: window.travel_date,
        start: window.start,
        end: window.end,
        days: window.days,
        dates: window.dates,
        entries: entries.into_iter().map(PlanEntryDto::from).collect(),
    }
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}
