//! 只读快照正文查询。

use std::path::Path;

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use train_core::{SnapshotRecord, SnapshotSource, is_iso_date};

use super::shared::merge_overrides_on;

const SNAPSHOT_COLUMNS: &str = "service_date, text, train_count, data_version, fetched_at, \
                                source, revision, content_hash";

pub struct SqliteSnapshotSource {
    pub(super) conn: Connection,
}

impl SqliteSnapshotSource {
    pub fn open(path: &Path) -> Result<Self> {
        if !path.is_file() {
            bail!("找不到快照数据库：{}", path.display());
        }
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .with_context(|| format!("打开快照数据库失败：{}", path.display()))?;
        Ok(Self { conn })
    }
}

impl SnapshotSource for SqliteSnapshotSource {
    fn read_window(&self, from: &str, to: &str) -> Result<Vec<SnapshotRecord>, String> {
        if !is_iso_date(from) || !is_iso_date(to) || from > to {
            return Ok(Vec::new());
        }
        let sql = format!(
            "SELECT {SNAPSHOT_COLUMNS} FROM dated_snapshot \
             WHERE service_date >= ?1 AND service_date <= ?2 ORDER BY service_date"
        );
        let mut statement = self
            .conn
            .prepare(&sql)
            .map_err(|error| format!("准备读取快照失败：{error}"))?;
        let rows = statement
            .query_map(params![from, to], map_row)
            .map_err(|error| format!("读取快照失败：{error}"))?;
        let mut records = Vec::new();
        for row in rows {
            let mut record = row.map_err(|error| format!("读取快照行失败：{error}"))?;
            record.text = merge_overrides_on(&self.conn, &record.service_date, &record.text)?;
            records.push(record);
        }
        Ok(records)
    }

    fn nearest(&self, reference_date: &str) -> Result<Option<SnapshotRecord>, String> {
        if !is_iso_date(reference_date) {
            return Ok(None);
        }
        let sql = format!(
            "SELECT {SNAPSHOT_COLUMNS} FROM dated_snapshot \
             ORDER BY ABS(julianday(service_date) - julianday(?1)), service_date LIMIT 1"
        );
        let record = self
            .conn
            .query_row(&sql, params![reference_date], map_row)
            .optional()
            .map_err(|error| format!("读取最近快照失败：{error}"))?;
        match record {
            Some(mut record) => {
                record.text = merge_overrides_on(&self.conn, &record.service_date, &record.text)?;
                Ok(Some(record))
            }
            None => Ok(None),
        }
    }
}

fn map_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SnapshotRecord> {
    Ok(SnapshotRecord {
        service_date: row.get(0)?,
        text: row.get(1)?,
        train_count: row.get::<_, i64>(2)?.max(0) as usize,
        data_version: row.get(3)?,
        fetched_at: row.get(4)?,
        source: row.get(5)?,
        revision: row.get(6)?,
        content_hash: row.get(7)?,
    })
}
