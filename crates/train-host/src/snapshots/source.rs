//! 只读快照正文查询。

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use train_core::{SnapshotRecord, SnapshotSchedule, SnapshotSource, SnapshotStop, is_iso_date};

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
        let mut schedules = load_schedules(&self.conn, from, to)?;
        for record in &mut records {
            record.schedules = schedules.remove(&record.service_date).unwrap_or_default();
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
                record.schedules =
                    load_schedules(&self.conn, &record.service_date, &record.service_date)?
                        .remove(&record.service_date)
                        .unwrap_or_default();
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
        schedules: Vec::new(),
        train_count: row.get::<_, i64>(2)?.max(0) as usize,
        data_version: row.get(3)?,
        fetched_at: row.get(4)?,
        source: row.get(5)?,
        revision: row.get(6)?,
        content_hash: row.get(7)?,
    })
}

fn load_schedules(
    conn: &Connection,
    from: &str,
    to: &str,
) -> Result<HashMap<String, Vec<SnapshotSchedule>>, String> {
    let mut statement = conn
        .prepare(
            "SELECT ts.service_date, ts.train_code, ts.train_no, ts.cancelled,
                    st.station_name, st.station_code, st.arrival_minutes, st.departure_minutes
             FROM train_schedule ts
             LEFT JOIN train_stop st
               ON st.service_date = ts.service_date AND st.train_code = ts.train_code
             WHERE ts.service_date >= ?1 AND ts.service_date <= ?2
             ORDER BY ts.service_date, ts.train_code, st.stop_sequence",
        )
        .map_err(|error| format!("准备读取结构化时刻表失败：{error}"))?;
    let rows = statement
        .query_map(params![from, to], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)? != 0,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<i64>>(6)?,
                row.get::<_, Option<i64>>(7)?,
            ))
        })
        .map_err(|error| format!("读取结构化时刻表失败：{error}"))?;
    let mut grouped: HashMap<String, Vec<SnapshotSchedule>> = HashMap::new();
    let mut current: Option<((String, String), SnapshotSchedule)> = None;
    for row in rows {
        let (
            service_date,
            train_code,
            train_no,
            cancelled,
            station_name,
            station_code,
            arrival,
            departure,
        ) = row.map_err(|error| format!("读取结构化时刻表行失败：{error}"))?;
        let key = (service_date.clone(), train_code.clone());
        if current
            .as_ref()
            .is_some_and(|(current_key, _)| current_key != &key)
            && let Some((_, schedule)) = current.take()
        {
            grouped
                .entry(schedule.service_date.clone())
                .or_default()
                .push(schedule);
        }
        if current.is_none() {
            current = Some((
                key,
                SnapshotSchedule {
                    service_date: service_date.clone(),
                    train_code,
                    train_no,
                    cancelled,
                    stops: Vec::new(),
                },
            ));
        }
        if let (Some(name), Some(arrival), Some(departure)) = (station_name, arrival, departure)
            && let Some((_, schedule)) = current.as_mut()
        {
            schedule.stops.push(SnapshotStop {
                station_name: name,
                station_code: station_code.unwrap_or_default(),
                arrival_min: arrival as i32,
                departure_min: departure as i32,
            });
        }
    }
    if let Some((_, schedule)) = current {
        grouped
            .entry(schedule.service_date.clone())
            .or_default()
            .push(schedule);
    }
    for schedules in grouped.values_mut() {
        schedules.retain(|schedule| schedule.stops.len() >= 2);
    }
    Ok(grouped)
}
