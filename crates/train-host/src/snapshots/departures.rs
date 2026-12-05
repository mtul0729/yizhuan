//! 按站按日发车查询。

use std::path::Path;

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OpenFlags, params};
use train_core::{index_station_name, is_iso_date};

use super::shared::{load_station_codes_on, rebuild_station_index_on};

/// 一条按站发车查询结果；比核心记录多出查询期关联的车次号。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StationDepartureRow {
    pub service_date: String,
    pub station_name: String,
    pub station_code: String,
    pub train_code: String,
    pub train_no: String,
    pub dep_min: i32,
    pub stop_seq: usize,
    pub cancelled: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StationDepartureQuery {
    pub dates: Vec<String>,
    pub rows: Vec<StationDepartureRow>,
}

/// 按站按日发车查询；旧快照第一次访问时先在同一连接内补建索引。
pub struct SqliteStationDepartureStore {
    pub(super) conn: Connection,
}

impl SqliteStationDepartureStore {
    pub fn open(path: &Path) -> Result<Self> {
        if !path.is_file() {
            bail!("找不到快照数据库：{}", path.display());
        }
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)
            .with_context(|| format!("打开快照数据库失败：{}", path.display()))?;
        Ok(Self { conn })
    }

    pub fn query(&mut self, station: &str, from: &str, to: &str) -> Result<StationDepartureQuery> {
        let name = index_station_name(station);
        if name.is_empty() || !is_iso_date(from) || !is_iso_date(to) || from > to {
            return Ok(StationDepartureQuery::default());
        }

        let snapshots: Vec<(String, i64, i64, String)> = {
            let mut statement = self.conn.prepare(
                "SELECT service_date, revision, station_index_revision, text
                 FROM dated_snapshot
                 WHERE service_date BETWEEN ?1 AND ?2
                 ORDER BY service_date",
            )?;
            let rows = statement.query_map(params![from, to], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })?;
            let mut snapshots = Vec::new();
            for row in rows {
                snapshots.push(row?);
            }
            snapshots
        };

        // 旧快照只在首次查询时补索引，之后直接读派生表。
        let stale: Vec<&(String, i64, i64, String)> = snapshots
            .iter()
            .filter(|(_, revision, index_revision, _)| *revision != *index_revision)
            .collect();
        if !stale.is_empty() {
            let transaction = self.conn.transaction()?;
            let station_codes = load_station_codes_on(&transaction)?;
            for (service_date, revision, _, text) in stale {
                rebuild_station_index_on(
                    &transaction,
                    service_date,
                    *revision,
                    text,
                    &station_codes,
                )?;
            }
            transaction.commit()?;
        }

        let rows = {
            let mut statement = self.conn.prepare(
                "SELECT d.service_date, d.station_name,
                        COALESCE(NULLIF(d.station_code, ''), si.telecode, '') AS station_code,
                        d.train_code,
                        COALESCE(i.train_no, '') AS train_no,
                        d.dep_min, d.stop_seq, d.cancelled
                 FROM station_departure d
                 JOIN dated_snapshot s ON s.service_date = d.service_date
                 LEFT JOIN station_identity si ON si.station_name = d.station_name
                 LEFT JOIN train_identity i
                   ON i.train_code = d.train_code
                  AND i.service_date = d.service_date
                  AND i.snapshot_revision = s.revision
                 WHERE d.station_name = ?1
                   AND d.service_date BETWEEN ?2 AND ?3
                 ORDER BY d.service_date, d.dep_min, d.train_code, d.stop_seq",
            )?;
            let rows = statement.query_map(params![name, from, to], |row| {
                Ok(StationDepartureRow {
                    service_date: row.get(0)?,
                    station_name: row.get(1)?,
                    station_code: row.get(2)?,
                    train_code: row.get(3)?,
                    train_no: row.get(4)?,
                    dep_min: row.get(5)?,
                    stop_seq: row.get::<_, i64>(6)?.max(0) as usize,
                    cancelled: row.get::<_, i64>(7)? != 0,
                })
            })?;
            let mut rows_out = Vec::new();
            for row in rows {
                rows_out.push(row?);
            }
            rows_out
        };

        Ok(StationDepartureQuery {
            dates: snapshots.into_iter().map(|(date, ..)| date).collect(),
            rows,
        })
    }
}
