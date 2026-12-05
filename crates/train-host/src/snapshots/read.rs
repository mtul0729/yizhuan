//! 快照读取与响应 view：日期校验、库路径解析、SQLite 打开和字段映射只在这里。

use std::fmt;
use std::path::Path;

use serde::Serialize;
use train_core::{SnapshotRecord, SnapshotSource, add_days_iso, days_between_iso, is_iso_date};

use super::{SqliteSnapshotSource, open_snapshots_db, resolve_snapshot_db};

const AROUND_BEFORE_DAYS: i32 = 2;
const AROUND_MAX_DAYS: i32 = 14;

#[derive(Debug, PartialEq, Eq)]
pub enum SnapshotReadError {
    InvalidInput(String),
    Failure(String),
}

impl fmt::Display for SnapshotReadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInput(message) | Self::Failure(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for SnapshotReadError {}

/// 窗口入口：HTTP 支持显式区间和 `date + days`，FFI 只使用显式区间。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowQuery {
    Range { from: String, to: String },
    Around { date: String, days: i32 },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotRecordView {
    service_date: String,
    train_count: usize,
    data_version: String,
    fetched_at: String,
    source: String,
    revision: i64,
    content_hash: String,
    text: String,
}

impl From<SnapshotRecord> for SnapshotRecordView {
    fn from(record: SnapshotRecord) -> Self {
        Self {
            service_date: record.service_date,
            train_count: record.train_count,
            data_version: record.data_version,
            fetched_at: record.fetched_at,
            source: record.source,
            revision: record.revision,
            content_hash: record.content_hash,
            text: record.text,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SnapshotWindowView {
    pub start: String,
    pub end: String,
    pub dates: Vec<String>,
    pub records: Vec<SnapshotRecordView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SnapshotNearestView {
    pub date: String,
    pub record: Option<SnapshotRecordView>,
}

pub fn read_window(
    data_dir: &Path,
    query: WindowQuery,
) -> Result<SnapshotWindowView, SnapshotReadError> {
    let (start, end) = match query {
        WindowQuery::Range { from, to } => {
            if !is_iso_date(&from) || !is_iso_date(&to) || from > to {
                return Err(invalid("from / to 需要合法的 YYYY-MM-DD，且 from ≤ to"));
            }
            (from, to)
        }
        WindowQuery::Around { date, days } => {
            if !is_iso_date(&date) {
                return Err(invalid("date 需要 YYYY-MM-DD"));
            }
            if !(0..=AROUND_MAX_DAYS).contains(&days) {
                return Err(invalid(format!(
                    "days 需要在 0–{AROUND_MAX_DAYS} 之间，收到 {days}"
                )));
            }
            (
                add_days_iso(&date, -AROUND_BEFORE_DAYS),
                add_days_iso(&date, days),
            )
        }
    };
    let dates = (0..=days_between_iso(&start, &end))
        .map(|offset| add_days_iso(&start, offset))
        .collect();
    let source = open_source(data_dir)?;
    let records = source
        .read_window(&start, &end)
        .map_err(SnapshotReadError::Failure)?;
    Ok(SnapshotWindowView {
        start,
        end,
        dates,
        records: records.into_iter().map(SnapshotRecordView::from).collect(),
    })
}

pub fn read_nearest(data_dir: &Path, date: &str) -> Result<SnapshotNearestView, SnapshotReadError> {
    if !is_iso_date(date) {
        return Err(invalid("date 需要 YYYY-MM-DD"));
    }
    let source = open_source(data_dir)?;
    let record = source.nearest(date).map_err(SnapshotReadError::Failure)?;
    Ok(SnapshotNearestView {
        date: date.to_string(),
        record: record.map(SnapshotRecordView::from),
    })
}

fn invalid(message: impl Into<String>) -> SnapshotReadError {
    SnapshotReadError::InvalidInput(message.into())
}

fn open_source(data_dir: &Path) -> Result<SqliteSnapshotSource, SnapshotReadError> {
    let path = resolve_snapshot_db(data_dir, None);
    open_snapshots_db(&path).map_err(|error| SnapshotReadError::Failure(error.to_string()))?;
    SqliteSnapshotSource::open(&path).map_err(|error| SnapshotReadError::Failure(error.to_string()))
}
