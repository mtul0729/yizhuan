//! 快照适配层内部共享的 SQL 辅助函数。

use std::collections::HashMap;

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use train_core::{
    RefreshJobRow, RefreshJobState, ServiceDayRow, ServiceDayStatus, SnapshotMeta, TrainOverride,
    apply_train_overrides, index_station_name, parse_station_departures,
};

pub(super) const JOB_KIND: &str = "service-day";

pub(super) fn iso_at(now_ms: i64) -> Result<String> {
    Ok(jiff::Timestamp::from_millisecond(now_ms)
        .context("时间戳超出可表示范围")?
        .to_string())
}

pub(super) fn merge_overrides_on(
    conn: &Connection,
    service_date: &str,
    text: &str,
) -> Result<String, String> {
    let overrides = load_overrides_on(conn, service_date)
        .map_err(|error| format!("读取车次覆盖失败：{error}"))?;
    Ok(if overrides.is_empty() {
        text.to_string()
    } else {
        apply_train_overrides(text, &overrides)
    })
}

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn get_job_on(conn: &Connection, service_date: &str) -> Result<Option<RefreshJobRow>> {
    conn.query_row(
        "SELECT service_date, state, priority, attempts, last_error, not_before, \
                created_at, started_at, finished_at FROM refresh_job \
         WHERE kind = ?1 AND key = ?2",
        params![JOB_KIND, service_date],
        map_job,
    )
    .optional()
    .context("读取刷新任务失败")
}

pub(super) fn list_days_on(conn: &Connection) -> Result<Vec<ServiceDayRow>> {
    let mut statement = conn.prepare(
        "SELECT service_date, status, source, data_version, train_count, \
                fetched_at, error FROM service_day ORDER BY service_date",
    )?;
    let rows = statement.query_map([], map_day)?;
    let mut days = Vec::new();
    for row in rows {
        days.push(row?);
    }
    Ok(days)
}

pub(super) fn list_jobs_on(conn: &Connection) -> Result<Vec<RefreshJobRow>> {
    let mut statement = conn.prepare(
        "SELECT service_date, state, priority, attempts, last_error, not_before, \
                created_at, started_at, finished_at FROM refresh_job \
         WHERE kind = ?1 ORDER BY service_date",
    )?;
    let rows = statement.query_map(params![JOB_KIND], map_job)?;
    let mut jobs = Vec::new();
    for row in rows {
        jobs.push(row?);
    }
    Ok(jobs)
}

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn save_day_on(conn: &Connection, row: &ServiceDayRow) -> Result<()> {
    conn.execute(
        "INSERT INTO service_day
           (service_date, status, source, data_version, train_count, fetched_at, error)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(service_date) DO UPDATE SET
           status = excluded.status,
           source = excluded.source,
           data_version = excluded.data_version,
           train_count = excluded.train_count,
           fetched_at = excluded.fetched_at,
           error = excluded.error",
        params![
            row.service_date,
            row.status.as_str(),
            row.source,
            row.data_version,
            row.train_count as i64,
            row.fetched_at,
            row.error
        ],
    )?;
    Ok(())
}

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn finish_job_on(conn: &Connection, service_date: &str, now_ms: i64) -> Result<()> {
    conn.execute(
        "UPDATE refresh_job
         SET state = 'done', finished_at = ?1, not_before = 0, last_error = ''
         WHERE kind = ?2 AND key = ?3",
        params![iso_at(now_ms)?, JOB_KIND, service_date],
    )?;
    Ok(())
}

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn fail_job_on(
    conn: &Connection,
    service_date: &str,
    status: ServiceDayStatus,
    message: &str,
    now_ms: i64,
    max_attempts: i64,
) -> Result<RefreshJobRow> {
    let current = get_job_on(conn, service_date)?;
    let attempts = current.as_ref().map_or(0, |job| job.attempts) + 1;
    let state = if attempts >= max_attempts {
        RefreshJobState::Failed
    } else {
        RefreshJobState::Pending
    };
    let not_before = now_ms + train_core::retry_delay_ms(status, attempts);
    conn.execute(
        "UPDATE refresh_job
         SET state = ?1, attempts = ?2, last_error = ?3, not_before = ?4, finished_at = ?5
         WHERE kind = ?6 AND key = ?7",
        params![
            state.as_str(),
            attempts,
            message,
            not_before,
            iso_at(now_ms)?,
            JOB_KIND,
            service_date
        ],
    )?;
    get_job_on(conn, service_date)?.context("刷新任务在失败记录后消失")
}

pub(super) fn map_day(row: &rusqlite::Row<'_>) -> rusqlite::Result<ServiceDayRow> {
    Ok(ServiceDayRow {
        service_date: row.get(0)?,
        status: ServiceDayStatus::parse(&row.get::<_, String>(1)?),
        source: row.get(2)?,
        data_version: row.get(3)?,
        train_count: row.get::<_, i64>(4)?.max(0) as usize,
        fetched_at: row.get(5)?,
        error: row.get(6)?,
    })
}

pub(super) fn map_job(row: &rusqlite::Row<'_>) -> rusqlite::Result<RefreshJobRow> {
    Ok(RefreshJobRow {
        service_date: row.get(0)?,
        state: RefreshJobState::parse(&row.get::<_, String>(1)?),
        priority: row.get(2)?,
        attempts: row.get(3)?,
        last_error: row.get(4)?,
        not_before: row.get(5)?,
        created_at: row.get(6)?,
        started_at: row.get(7)?,
        finished_at: row.get(8)?,
    })
}

pub(super) fn snapshot_meta_on(
    conn: &Connection,
    service_date: &str,
) -> Result<Option<SnapshotMeta>> {
    conn.query_row(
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

pub(super) fn load_train_nos_on(
    conn: &Connection,
    service_date: &str,
) -> Result<HashMap<String, String>> {
    let mut statement = conn.prepare(
        "SELECT train_code, train_no FROM train_identity
         WHERE service_date = ?1 AND train_no <> ''",
    )?;
    let rows = statement.query_map(params![service_date], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut map = HashMap::new();
    for row in rows {
        let (code, train_no) = row?;
        if !code.is_empty() && !train_no.is_empty() {
            map.insert(code, train_no);
        }
    }
    Ok(map)
}

pub(super) fn load_station_codes_on(conn: &Connection) -> Result<HashMap<String, String>> {
    let mut statement = conn.prepare("SELECT station_name, telecode FROM station_identity")?;
    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut map = HashMap::new();
    for row in rows {
        let (name, code) = row?;
        let name = index_station_name(&name);
        let code = code.trim().to_uppercase();
        let valid = code.chars().count() == 3
            && code
                .chars()
                .all(|ch| ch.is_ascii_uppercase() && ch.is_ascii_alphabetic());
        if !name.is_empty() && valid {
            map.insert(name, code);
        }
    }
    Ok(map)
}

pub(super) fn load_overrides_on(
    conn: &Connection,
    service_date: &str,
) -> Result<Vec<TrainOverride>> {
    let mut statement = conn.prepare(
        "SELECT train_code, text FROM train_override
         WHERE service_date = ?1 ORDER BY train_code",
    )?;
    let rows = statement.query_map(params![service_date], |row| {
        Ok(TrainOverride::new(
            &row.get::<_, String>(0)?,
            &row.get::<_, String>(1)?,
        ))
    })?;
    let mut overrides = Vec::new();
    for row in rows {
        overrides.push(row?);
    }
    Ok(overrides)
}

/// 用“整日正文 + 覆盖”重建按站索引，并记录索引对应的快照版本。
pub(super) fn rebuild_station_index_on(
    conn: &Connection,
    service_date: &str,
    revision: i64,
    text: &str,
    station_codes: &HashMap<String, String>,
) -> Result<()> {
    let overrides = load_overrides_on(conn, service_date)?;
    let merged = if overrides.is_empty() {
        text.to_string()
    } else {
        apply_train_overrides(text, &overrides)
    };
    let rows = parse_station_departures(service_date, &merged, station_codes);
    conn.execute(
        "DELETE FROM station_departure WHERE service_date = ?1",
        params![service_date],
    )?;
    {
        let mut insert = conn.prepare(
            "INSERT OR REPLACE INTO station_departure (
               service_date, station_name, station_code, train_code,
               dep_min, stop_seq, cancelled
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )?;
        for row in &rows {
            insert.execute(params![
                row.service_date,
                row.station_name,
                row.station_code,
                row.train_code,
                row.dep_min,
                row.stop_seq as i64,
                if row.cancelled { 1 } else { 0 }
            ])?;
        }
    }
    conn.execute(
        "UPDATE dated_snapshot SET station_index_revision = ?1 WHERE service_date = ?2",
        params![revision, service_date],
    )?;
    Ok(())
}
