//! 按需同步账本：判断服务日是否新鲜、是否被退避挡住，以及失败后何时重试。
//!
//! 核心不打开 SQLite 也不检查文件；账本行由外壳读出后传入，写入策略再由外壳
//! 以事务落库。这里只保留与 TypeScript `snapshotLedger.ts` 对齐的纯语义。

use std::collections::HashMap;

use jiff::Timestamp;

use crate::dated_snapshots::{add_days_iso, days_between_iso};

/// 快照默认新鲜期：10 分钟。查询触发的补全不应反复刷新同一天。
pub const DEFAULT_SNAPSHOT_TTL_MS: i64 = 10 * 60 * 1000;
/// 单个服务日默认最多尝试次数；超过后任务标为 `failed`，等待人工或远期重试。
pub const DEFAULT_SNAPSHOT_MAX_ATTEMPTS: i64 = 5;

const RETRY_DELAYS_MS: [i64; 4] = [
    2 * 60 * 1000,
    8 * 60 * 1000,
    30 * 60 * 1000,
    120 * 60 * 1000,
];
const NOT_ON_SALE_DELAY_MS: i64 = 6 * 60 * 60 * 1000;
const VALIDATION_DELAY_MS: i64 = 24 * 60 * 60 * 1000;

/// 一个服务日的上游结果状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceDayStatus {
    Ok,
    NotOnSale,
    UpstreamError,
    Invalid,
}

impl ServiceDayStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::NotOnSale => "not-on-sale",
            Self::UpstreamError => "upstream-error",
            Self::Invalid => "invalid",
        }
    }

    /// 未知状态按上游失败处理，避免坏数据被当成新鲜快照。
    pub fn parse(text: &str) -> Self {
        match text {
            "ok" => Self::Ok,
            "not-on-sale" => Self::NotOnSale,
            "invalid" => Self::Invalid,
            _ => Self::UpstreamError,
        }
    }
}

/// 刷新任务状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshJobState {
    Pending,
    Running,
    Done,
    Failed,
}

impl RefreshJobState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Done => "done",
            Self::Failed => "failed",
        }
    }

    pub fn parse(text: &str) -> Self {
        match text {
            "running" => Self::Running,
            "done" => Self::Done,
            "failed" => Self::Failed,
            _ => Self::Pending,
        }
    }
}

/// 盘点时单个服务日在窗口里的状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapshotPlanState {
    Fresh,
    Missing,
    Stale,
    Blocked,
}

impl SnapshotPlanState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fresh => "fresh",
            Self::Missing => "missing",
            Self::Stale => "stale",
            Self::Blocked => "blocked",
        }
    }
}

/// `service_day` 账本行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceDayRow {
    pub service_date: String,
    pub status: ServiceDayStatus,
    pub source: String,
    pub data_version: String,
    pub train_count: usize,
    pub fetched_at: String,
    pub error: String,
}

/// `refresh_job` 账本行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefreshJobRow {
    pub service_date: String,
    pub state: RefreshJobState,
    pub priority: i64,
    pub attempts: i64,
    pub last_error: String,
    pub not_before: i64,
    pub created_at: String,
    pub started_at: String,
    pub finished_at: String,
}

/// 刷新窗口：乘车日前两天到乘车日 + 到达日上限。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotWindow {
    pub travel_date: String,
    pub start: String,
    pub end: String,
    pub days: i32,
    pub dates: Vec<String>,
}

/// 盘点结果中的单个服务日。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotPlanEntry {
    pub service_date: String,
    pub state: SnapshotPlanState,
    pub train_count: usize,
    pub fetched_at: String,
    pub attempts: i64,
    pub not_before: i64,
    pub error: String,
}

/// 失败后的下一次可尝试时间；调用方只负责把它写进任务。
pub fn retry_delay_ms(status: ServiceDayStatus, attempts: i64) -> i64 {
    match status {
        ServiceDayStatus::NotOnSale => NOT_ON_SALE_DELAY_MS,
        ServiceDayStatus::Invalid => VALIDATION_DELAY_MS,
        ServiceDayStatus::Ok | ServiceDayStatus::UpstreamError => {
            let index = (attempts.max(1) - 1).clamp(0, RETRY_DELAYS_MS.len() as i64 - 1);
            RETRY_DELAYS_MS[index as usize]
        }
    }
}

/// 上车次失败类型映射为账本状态，对齐 `snapshotSync.statusForFailure`。
pub fn failure_status(failure: Option<&str>) -> ServiceDayStatus {
    match failure {
        Some("no-service") => ServiceDayStatus::NotOnSale,
        Some("validation") => ServiceDayStatus::Invalid,
        _ => ServiceDayStatus::UpstreamError,
    }
}

/// 刷新窗口：乘车日前两天（跨两夜的车）到乘车日 + 到达日上限。
pub fn snapshot_window(travel_date: &str, days: i32) -> SnapshotWindow {
    let horizon = days.max(0);
    let start = add_days_iso(travel_date, -2);
    let end = add_days_iso(travel_date, horizon);
    let mut dates = Vec::new();
    let total = days_between_iso(&start, &end);
    for offset in 0..=total {
        dates.push(add_days_iso(&start, offset));
    }
    SnapshotWindow {
        travel_date: travel_date.to_string(),
        start,
        end,
        days: horizon,
        dates,
    }
}

/// 账本时间戳按 RFC 3339 解析为毫秒；空串或坏值视为无效。
fn timestamp_ms(text: &str) -> Option<i64> {
    text.parse::<Timestamp>()
        .ok()
        .map(|timestamp| timestamp.as_millisecond())
}

/// 服务日是否有可用的新鲜快照：状态 ok、取数时间可解析且未超过 TTL。
pub fn is_fresh(row: Option<&ServiceDayRow>, now_ms: i64, ttl_ms: i64) -> bool {
    let Some(row) = row else {
        return false;
    };
    if row.status != ServiceDayStatus::Ok || row.fetched_at.is_empty() {
        return false;
    }
    timestamp_ms(&row.fetched_at).is_some_and(|fetched| now_ms - fetched < ttl_ms)
}

/// 为乘车日窗口排出每天的状态。`has_file` 只回答“该服务日是否有快照正文”。
pub fn plan_snapshot_dates<F>(
    window: &SnapshotWindow,
    days: &HashMap<String, ServiceDayRow>,
    jobs: &HashMap<String, RefreshJobRow>,
    has_file: F,
    now_ms: i64,
    ttl_ms: i64,
) -> Vec<SnapshotPlanEntry>
where
    F: Fn(&str) -> bool,
{
    let mut result = Vec::with_capacity(window.dates.len());
    for service_date in &window.dates {
        let day = days.get(service_date.as_str());
        let job = jobs.get(service_date.as_str());
        let exists = has_file(service_date);
        let state = if is_fresh(day, now_ms, ttl_ms) && exists {
            SnapshotPlanState::Fresh
        } else if job.is_some_and(|job| {
            job.not_before > now_ms
                && matches!(
                    job.state,
                    RefreshJobState::Pending | RefreshJobState::Failed
                )
        }) {
            SnapshotPlanState::Blocked
        } else if exists || day.is_some() {
            SnapshotPlanState::Stale
        } else {
            SnapshotPlanState::Missing
        };
        let error = day
            .map(|day| day.error.as_str())
            .filter(|error| !error.is_empty())
            .or_else(|| {
                job.map(|job| job.last_error.as_str())
                    .filter(|error| !error.is_empty())
            })
            .unwrap_or_default()
            .to_string();
        result.push(SnapshotPlanEntry {
            service_date: service_date.clone(),
            state,
            train_count: day.map_or(0, |day| day.train_count),
            fetched_at: day.map_or("", |day| day.fetched_at.as_str()).to_string(),
            attempts: job.map_or(0, |job| job.attempts),
            not_before: job.map_or(0, |job| job.not_before),
            error,
        });
    }
    result
}

/// 入队优先级：越接近乘车日越高，远日按 10 分递减。
pub fn snapshot_priority(travel_date: &str, service_date: &str) -> i64 {
    let distance = i64::from(days_between_iso(travel_date, service_date).abs());
    100 - distance * 10
}

/// 已有任务正在执行或仍在退避期内时，不重复入队。
pub fn should_enqueue(existing: Option<&RefreshJobRow>, now_ms: i64) -> bool {
    !existing.is_some_and(|job| {
        job.state == RefreshJobState::Running
            || (job.state == RefreshJobState::Pending && job.not_before > now_ms)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_798_761_600_000; // 2026-12-01T00:00:00Z

    fn day(status: ServiceDayStatus, fetched_offset_ms: i64, error: &str) -> ServiceDayRow {
        ServiceDayRow {
            service_date: "2026-12-05".to_string(),
            status,
            source: "test".to_string(),
            data_version: "v1".to_string(),
            train_count: 7,
            fetched_at: Timestamp::from_millisecond(NOW + fetched_offset_ms)
                .unwrap()
                .to_string(),
            error: error.to_string(),
        }
    }

    fn job(
        state: RefreshJobState,
        attempts: i64,
        not_before: i64,
        last_error: &str,
    ) -> RefreshJobRow {
        RefreshJobRow {
            service_date: "2026-12-05".to_string(),
            state,
            priority: 100,
            attempts,
            last_error: last_error.to_string(),
            not_before,
            created_at: String::new(),
            started_at: String::new(),
            finished_at: String::new(),
        }
    }

    fn map_day(row: ServiceDayRow) -> HashMap<String, ServiceDayRow> {
        HashMap::from([(row.service_date.clone(), row)])
    }

    fn map_job(row: RefreshJobRow) -> HashMap<String, RefreshJobRow> {
        HashMap::from([(row.service_date.clone(), row)])
    }

    #[test]
    fn window_covers_two_nights_before_and_arrival_horizon() {
        let window = snapshot_window("2026-12-05", 2);
        assert_eq!(window.start, "2026-12-03");
        assert_eq!(window.end, "2026-12-07");
        assert_eq!(
            window.dates,
            vec![
                "2026-12-03",
                "2026-12-04",
                "2026-12-05",
                "2026-12-06",
                "2026-12-07",
            ]
        );

        let same_day = snapshot_window("2026-12-05", -3);
        assert_eq!(same_day.days, 0);
        assert_eq!(same_day.end, "2026-12-05");
        assert_eq!(same_day.dates.len(), 3);
    }

    #[test]
    fn retry_delay_maps_status_and_clamps_attempts() {
        let upstream = ServiceDayStatus::UpstreamError;
        assert_eq!(retry_delay_ms(upstream, 0), 2 * 60 * 1000);
        assert_eq!(retry_delay_ms(upstream, 1), 2 * 60 * 1000);
        assert_eq!(retry_delay_ms(upstream, 2), 8 * 60 * 1000);
        assert_eq!(retry_delay_ms(upstream, 3), 30 * 60 * 1000);
        assert_eq!(retry_delay_ms(upstream, 4), 120 * 60 * 1000);
        assert_eq!(retry_delay_ms(upstream, 99), 120 * 60 * 1000);
        assert_eq!(
            retry_delay_ms(ServiceDayStatus::NotOnSale, 99),
            6 * 60 * 60 * 1000
        );
        assert_eq!(
            retry_delay_ms(ServiceDayStatus::Invalid, 1),
            24 * 60 * 60 * 1000
        );
    }

    #[test]
    fn freshness_requires_ok_status_valid_time_and_ttl() {
        let fresh = day(ServiceDayStatus::Ok, -60_000, "");
        assert!(is_fresh(Some(&fresh), NOW, DEFAULT_SNAPSHOT_TTL_MS));
        assert!(!is_fresh(Some(&fresh), NOW, 60_000));
        assert!(is_fresh(Some(&fresh), NOW, 60_001));

        let old = day(ServiceDayStatus::Ok, -DEFAULT_SNAPSHOT_TTL_MS, "");
        assert!(!is_fresh(Some(&old), NOW, DEFAULT_SNAPSHOT_TTL_MS));

        let failed = day(ServiceDayStatus::UpstreamError, -60_000, "boom");
        assert!(!is_fresh(Some(&failed), NOW, DEFAULT_SNAPSHOT_TTL_MS));

        let mut malformed = fresh;
        malformed.fetched_at = "not-a-time".to_string();
        assert!(!is_fresh(Some(&malformed), NOW, DEFAULT_SNAPSHOT_TTL_MS));
        assert!(!is_fresh(None, NOW, DEFAULT_SNAPSHOT_TTL_MS));
    }

    #[test]
    fn plan_prefers_fresh_then_blocked_then_stale() {
        let window = snapshot_window("2026-12-05", 0);
        let fresh_day = day(ServiceDayStatus::Ok, -60_000, "");
        let entries = plan_snapshot_dates(
            &window,
            &map_day(fresh_day.clone()),
            &HashMap::new(),
            |date| date == "2026-12-05",
            NOW,
            DEFAULT_SNAPSHOT_TTL_MS,
        );
        let entry = entries
            .iter()
            .find(|entry| entry.service_date == "2026-12-05")
            .unwrap();
        assert_eq!(entry.state, SnapshotPlanState::Fresh);
        assert_eq!(entry.train_count, 7);

        // 账本新鲜但正文缺失时不能报 fresh，仍要补文件。
        let missing_file = plan_snapshot_dates(
            &window,
            &map_day(fresh_day),
            &HashMap::new(),
            |_| false,
            NOW,
            DEFAULT_SNAPSHOT_TTL_MS,
        );
        let entry = missing_file
            .iter()
            .find(|entry| entry.service_date == "2026-12-05")
            .unwrap();
        assert_eq!(entry.state, SnapshotPlanState::Stale);

        let blocked_job = job(RefreshJobState::Pending, 1, NOW + 60_000, "network");
        let blocked = plan_snapshot_dates(
            &window,
            &HashMap::new(),
            &map_job(blocked_job),
            |_| true,
            NOW,
            DEFAULT_SNAPSHOT_TTL_MS,
        );
        let entry = blocked
            .iter()
            .find(|entry| entry.service_date == "2026-12-05")
            .unwrap();
        assert_eq!(entry.state, SnapshotPlanState::Blocked);
        assert_eq!(entry.error, "network");
        assert_eq!(entry.attempts, 1);
        assert_eq!(entry.not_before, NOW + 60_000);

        let failed_job = job(
            RefreshJobState::Failed,
            5,
            NOW + 24 * 60 * 60 * 1000,
            "invalid",
        );
        let blocked = plan_snapshot_dates(
            &window,
            &HashMap::new(),
            &map_job(failed_job),
            |_| false,
            NOW,
            DEFAULT_SNAPSHOT_TTL_MS,
        );
        assert_eq!(blocked.last().unwrap().state, SnapshotPlanState::Blocked);

        let due_job = job(RefreshJobState::Pending, 1, NOW - 1, "");
        let due = plan_snapshot_dates(
            &window,
            &HashMap::new(),
            &map_job(due_job),
            |_| false,
            NOW,
            DEFAULT_SNAPSHOT_TTL_MS,
        );
        assert_eq!(due.last().unwrap().state, SnapshotPlanState::Missing);
    }

    #[test]
    fn plan_uses_day_error_before_job_error() {
        let window = snapshot_window("2026-12-05", 0);
        let stale_day = day(ServiceDayStatus::Invalid, -60_000, "校验失败");
        let mut stale_job = job(RefreshJobState::Pending, 2, NOW - 1, "旧错误");
        stale_job.service_date = "2026-12-05".to_string();
        let entries = plan_snapshot_dates(
            &window,
            &map_day(stale_day),
            &map_job(stale_job),
            |_| false,
            NOW,
            DEFAULT_SNAPSHOT_TTL_MS,
        );
        let entry = entries
            .iter()
            .find(|entry| entry.service_date == "2026-12-05")
            .unwrap();
        assert_eq!(entry.state, SnapshotPlanState::Stale);
        assert_eq!(entry.error, "校验失败");
        assert_eq!(entry.attempts, 2);
    }

    #[test]
    fn priority_and_enqueue_skip_follow_ledger_rules() {
        assert_eq!(snapshot_priority("2026-12-05", "2026-12-05"), 100);
        assert_eq!(snapshot_priority("2026-12-05", "2026-12-03"), 80);
        assert_eq!(snapshot_priority("2026-12-05", "2026-12-07"), 80);

        assert!(should_enqueue(None, NOW));
        assert!(!should_enqueue(
            Some(&job(RefreshJobState::Running, 0, 0, "")),
            NOW
        ));
        assert!(!should_enqueue(
            Some(&job(RefreshJobState::Pending, 1, NOW + 1, "")),
            NOW
        ));
        assert!(should_enqueue(
            Some(&job(RefreshJobState::Pending, 1, NOW - 1, "")),
            NOW
        ));
        // TypeScript 只在 running 或 pending 且未到期时跳过，失败任务可重新入队。
        assert!(should_enqueue(
            Some(&job(RefreshJobState::Failed, 5, NOW + 60_000, "")),
            NOW
        ));
    }
}
