//! 车次与站名身份仓库，以及逐车状态写入。

use std::collections::{HashMap, HashSet};
use std::path::Path;

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use train_core::service_calendar::base_code;
use train_core::{
    RunStatus, ServiceStatusRecord, TrainIdentityRecord, enrich_snapshot_identity,
    identity_source_priority, is_iso_date, is_telecode, is_valid_train_no,
    parse_station_name_index, service_status_source_priority,
};

use super::shared::{load_station_codes_on, load_train_nos_on, rebuild_schedules_on};
use crate::service_status::ServiceStatusStore;

/// 从路路通 `runtime/station_name.js` 导入站名 → 电报码；文件缺失时返回 0。
pub fn import_station_codes_from_runtime(
    store: &SqliteIdentityStore,
    cache_dir: &Path,
    now_ms: i64,
) -> Result<usize> {
    let path = cache_dir.join("runtime").join("station_name.js");
    if !path.is_file() {
        return Ok(0);
    }
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("读取站名电报码失败：{}", path.display()))?;
    let stations = parse_station_name_index(&text);
    store.import_stations(&stations, "lulutong", now_ms)
}

/// 写入车次身份、回填状态中的空 `train_no`，返回需要重写正文的服务日。
pub(super) fn write_identities_on(
    conn: &Connection,
    records: &[TrainIdentityRecord],
) -> Result<Vec<String>> {
    let mut statement = conn.prepare(
        "INSERT INTO train_identity (
           train_code, service_date, train_no, snapshot_revision, checked_at, source,
           source_priority
         ) VALUES (
           ?1, ?2, ?3,
           COALESCE(?4, (SELECT revision FROM dated_snapshot WHERE service_date = ?5), 0),
           ?6, ?7, ?8
         )
         ON CONFLICT(train_code, service_date) DO UPDATE SET
           train_no = excluded.train_no,
           snapshot_revision = excluded.snapshot_revision,
           checked_at = excluded.checked_at,
           source = excluded.source,
           source_priority = excluded.source_priority",
    )?;
    let mut link = conn.prepare(
        "UPDATE train_service_status
         SET train_no = ?1
         WHERE train_code = ?2 AND service_date = ?3 AND train_no = ''",
    )?;
    let mut dates = Vec::new();
    let mut seen = HashSet::new();
    for record in records {
        let code = base_code(&record.train_code);
        let train_no = record.train_no.trim();
        if code.is_empty() || !is_iso_date(&record.service_date) || !is_valid_train_no(train_no) {
            continue;
        }
        statement.execute(params![
            code,
            record.service_date,
            train_no,
            record.snapshot_revision,
            record.service_date,
            record.checked_at,
            record.source,
            identity_source_priority(&record.source, record.source_priority)
        ])?;
        link.execute(params![train_no, code, record.service_date])?;
        if seen.insert(record.service_date.clone()) {
            dates.push(record.service_date.clone());
        }
    }
    Ok(dates)
}

/// 身份晚到后把新身份补进已存正文；内容哈希不看身份，无需改 revision。
pub(super) fn reenrich_stored_snapshot_on(conn: &Connection, service_date: &str) -> Result<()> {
    let train_nos = load_train_nos_on(conn, service_date)?;
    let station_codes = load_station_codes_on(conn)?;
    if train_nos.is_empty() && station_codes.is_empty() {
        return Ok(());
    }
    let snapshot = conn
        .query_row(
            "SELECT text, data_version, source, revision FROM dated_snapshot
             WHERE service_date = ?1",
            params![service_date],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            },
        )
        .optional()?;
    let Some((text, data_version, source, revision)) = snapshot else {
        return Ok(());
    };
    let enriched = enrich_snapshot_identity(&text, &train_nos, &station_codes);
    if enriched != text {
        conn.execute(
            "UPDATE dated_snapshot SET text = ?1 WHERE service_date = ?2",
            params![enriched, service_date],
        )?;
    }
    rebuild_schedules_on(
        conn,
        service_date,
        &enriched,
        &station_codes,
        &data_version,
        &source,
        revision,
    )?;
    Ok(())
}

/// 站名电报码更新后，把所有已存快照正文补一遍身份；不改变 revision。
fn reenrich_all_stored_snapshots_on(conn: &Connection) -> Result<()> {
    let dates: Vec<String> = {
        let mut statement =
            conn.prepare("SELECT service_date FROM dated_snapshot ORDER BY service_date")?;
        let rows = statement.query_map([], |row| row.get(0))?;
        let mut dates = Vec::new();
        for row in rows {
            dates.push(row?);
        }
        dates
    };
    for service_date in dates {
        reenrich_stored_snapshot_on(conn, &service_date)?;
    }
    Ok(())
}

/// 车次与站名身份仓库：与 TypeScript `SqliteIdentityStore` 对齐。
pub struct SqliteIdentityStore {
    pub(super) conn: Connection,
}

impl SqliteIdentityStore {
    pub fn open(path: &Path) -> Result<Self> {
        if !path.is_file() {
            bail!("找不到快照数据库：{}", path.display());
        }
        let conn = super::schema::open_snapshots_db(path)?;
        Ok(Self { conn })
    }

    /// 导入站名 → 电报码；返回提交的合法条目数，不区分是否真的变化。
    pub fn import_stations(
        &self,
        stations: &HashMap<String, String>,
        source: &str,
        now_ms: i64,
    ) -> Result<usize> {
        let transaction = self.conn.unchecked_transaction()?;
        let mut written = 0;
        {
            let mut statement = transaction.prepare(
                "INSERT INTO station_identity (
                   station_name, telecode, source, updated_at, source_priority
                 ) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(station_name) DO UPDATE SET
                   telecode = excluded.telecode,
                   source = excluded.source,
                   updated_at = excluded.updated_at,
                   source_priority = excluded.source_priority
                 WHERE station_identity.telecode <> excluded.telecode",
            )?;
            for (name, telecode) in stations {
                let code = telecode.trim().to_uppercase();
                if name.is_empty() || !is_telecode(&code) {
                    continue;
                }
                statement.execute(params![
                    name,
                    code,
                    source,
                    now_ms,
                    identity_source_priority(source, None)
                ])?;
                written += 1;
            }
        }
        if written > 0 {
            reenrich_all_stored_snapshots_on(&transaction)?;
        }
        transaction.commit()?;
        Ok(written)
    }

    /// 身份先于状态落库时，把同一车次 / 服务日下空的 `train_no` 补上。
    pub fn link_statuses(&self, service_date: &str) -> Result<usize> {
        if !is_iso_date(service_date) {
            return Ok(0);
        }
        Ok(self.conn.execute(
            "UPDATE train_service_status
             SET train_no = (
               SELECT i.train_no FROM train_identity i
               WHERE i.train_code = train_service_status.train_code
                 AND i.service_date = train_service_status.service_date
             )
             WHERE service_date = ?1
               AND train_no = ''
               AND EXISTS (
                 SELECT 1 FROM train_identity i
                 WHERE i.train_code = train_service_status.train_code
                   AND i.service_date = train_service_status.service_date
               )",
            params![service_date],
        )?)
    }

    /// 某服务日已核验过的车次号，按车次排序后截断。
    pub fn status_codes(&self, service_date: &str, limit: usize) -> Result<Vec<String>> {
        if !is_iso_date(service_date) {
            return Ok(Vec::new());
        }
        let mut statement = self.conn.prepare(
            "SELECT train_code FROM train_service_status
             WHERE service_date = ?1
             ORDER BY train_code
             LIMIT ?2",
        )?;
        let rows = statement.query_map(params![service_date, limit.max(1) as i64], |row| {
            row.get::<_, String>(0)
        })?;
        let mut codes = Vec::new();
        for row in rows {
            codes.push(row?);
        }
        Ok(codes)
    }

    /// 读取同一服务日的逐车开行状态；缺失的代码不出现在结果里。
    pub fn read_statuses(
        &self,
        codes: &[String],
        service_date: &str,
    ) -> Result<HashMap<String, ServiceStatusRecord>> {
        let mut statement = self.conn.prepare(
            "SELECT s.train_code, s.status, s.checked_at, s.source, s.source_priority,
                    s.snapshot_revision, s.train_no, s.attempts, s.last_attempt_at,
                    COALESCE(d.revision, 0), COALESCE(i.train_no, '')
               FROM train_service_status s
               LEFT JOIN dated_snapshot d ON d.service_date = s.service_date
               LEFT JOIN train_identity i
                 ON i.train_code = s.train_code AND i.service_date = s.service_date
              WHERE s.train_code = ?1 AND s.service_date = ?2",
        )?;
        let mut records = HashMap::new();
        for code in codes {
            let code = base_code(code);
            if code.is_empty() {
                continue;
            }
            let record = statement
                .query_row(params![code, service_date], |row| {
                    let snapshot_revision: i64 = row.get(5)?;
                    let current_revision: i64 = row.get(9)?;
                    if snapshot_revision != current_revision {
                        return Ok(None);
                    }
                    let train_no: String = row.get(6)?;
                    let current_train_no: String = row.get(10)?;
                    if !current_train_no.is_empty()
                        && !train_no.is_empty()
                        && current_train_no != train_no
                    {
                        return Ok(None);
                    }
                    Ok(Some(ServiceStatusRecord {
                        train_code: row.get(0)?,
                        service_date: service_date.to_string(),
                        status: RunStatus::from_i64(row.get(1)?),
                        checked_at: row.get(2)?,
                        source: row.get(3)?,
                        source_priority: Some(row.get(4)?),
                        snapshot_revision: Some(snapshot_revision),
                        train_no: (!train_no.is_empty()).then_some(train_no),
                        attempts: Some(row.get(7)?),
                        last_attempt_at: Some(row.get(8)?),
                    }))
                })
                .optional()?
                .flatten();
            if let Some(record) = record {
                records.insert(code, record);
            }
        }
        Ok(records)
    }

    /// 写入逐车开行状态；来源优先级与 revision 由 SQL 统一回填。
    pub fn write_statuses(&self, records: &[ServiceStatusRecord]) -> Result<()> {
        write_statuses_on(&self.conn, records)
    }

    /// 当前快照版本下已有合法 `train_no` 的车次集合。
    pub fn read_many_trains(
        &self,
        codes: &[String],
        service_date: &str,
    ) -> Result<HashSet<String>> {
        let mut result = HashSet::new();
        if !is_iso_date(service_date) {
            return Ok(result);
        }
        let mut normalized = Vec::new();
        let mut seen = HashSet::new();
        for raw in codes {
            let code = base_code(raw);
            if code.is_empty() || !seen.insert(code.clone()) {
                continue;
            }
            normalized.push(code);
        }
        for chunk in normalized.chunks(400) {
            let placeholders = vec!["?"; chunk.len()].join(", ");
            let sql = format!(
                "SELECT i.train_code FROM train_identity i
                 LEFT JOIN dated_snapshot d ON d.service_date = i.service_date
                 WHERE i.service_date = ?1
                   AND i.train_code IN ({placeholders})
                   AND i.train_no <> ''
                   AND i.snapshot_revision = COALESCE(d.revision, 0)"
            );
            let mut statement = self.conn.prepare(&sql)?;
            let mut values: Vec<&dyn rusqlite::ToSql> = Vec::with_capacity(chunk.len() + 1);
            let date = service_date.to_string();
            values.push(&date);
            for code in chunk {
                values.push(code);
            }
            let rows =
                statement.query_map(params_from_iter(values), |row| row.get::<_, String>(0))?;
            for row in rows {
                result.insert(row?);
            }
        }
        Ok(result)
    }

    pub fn snapshot_revision(&self, service_date: &str) -> Result<i64> {
        Ok(self
            .conn
            .query_row(
                "SELECT revision FROM dated_snapshot WHERE service_date = ?1",
                params![service_date],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or(0))
    }

    /// 写入车次身份并回填状态 / 正文；状态与正文在同一事务内完成。
    pub fn write_trains(&self, records: &[TrainIdentityRecord]) -> Result<()> {
        if records.is_empty() {
            return Ok(());
        }
        let transaction = self.conn.unchecked_transaction()?;
        let dates = write_identities_on(&transaction, records)?;
        for date in dates {
            reenrich_stored_snapshot_on(&transaction, &date)?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// 当前快照版本下已获取 `train_no` 的车次数。
    pub fn train_count(&self, service_date: &str) -> Result<usize> {
        if !is_iso_date(service_date) {
            return Ok(0);
        }
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM train_identity i
             WHERE i.service_date = ?1
               AND i.train_no <> ''
               AND i.snapshot_revision = COALESCE(
                 (SELECT revision FROM dated_snapshot WHERE service_date = i.service_date), 0
               )",
            params![service_date],
            |row| row.get(0),
        )?;
        Ok(count.max(0) as usize)
    }

    /// 已导入的站点身份总数。
    pub fn station_count(&self) -> Result<usize> {
        let count: i64 =
            self.conn
                .query_row("SELECT COUNT(*) FROM station_identity", [], |row| {
                    row.get(0)
                })?;
        Ok(count.max(0) as usize)
    }
}

impl ServiceStatusStore for SqliteIdentityStore {
    fn read_many(
        &mut self,
        codes: &[String],
        service_date: &str,
    ) -> Result<HashMap<String, ServiceStatusRecord>> {
        self.read_statuses(codes, service_date)
    }

    fn write_many(&mut self, records: &[ServiceStatusRecord]) -> Result<()> {
        self.write_statuses(records)
    }
}

/// 写入逐车状态；revision 与 train_no 由 SQL 按当前落库状态回填。
pub(super) fn write_statuses_on(conn: &Connection, records: &[ServiceStatusRecord]) -> Result<()> {
    let mut statement = conn.prepare(
        "INSERT INTO train_service_status (
           train_code, service_date, status, checked_at, source,
           source_priority, snapshot_revision, attempts, last_attempt_at, train_no
         ) VALUES (
           ?1, ?2, ?3, ?4, ?5,
           ?6,
           COALESCE(?7, (SELECT revision FROM dated_snapshot WHERE service_date = ?8), 0),
           ?9, ?10,
           COALESCE(?11, (SELECT train_no FROM train_identity
                          WHERE train_code = ?12 AND service_date = ?13), '')
         )
         ON CONFLICT(train_code, service_date) DO UPDATE SET
           status = excluded.status,
           checked_at = excluded.checked_at,
           source = excluded.source,
           source_priority = excluded.source_priority,
           snapshot_revision = excluded.snapshot_revision,
           attempts = excluded.attempts,
           last_attempt_at = excluded.last_attempt_at,
           train_no = excluded.train_no
         WHERE excluded.source_priority >= train_service_status.source_priority
           AND (excluded.status != ?14
                OR train_service_status.status = ?15)",
    )?;
    for record in records {
        let code = base_code(&record.train_code);
        if code.is_empty() || !is_iso_date(&record.service_date) {
            continue;
        }
        let attempts = if record.status == RunStatus::Unknown {
            record.attempts.unwrap_or(1).max(1)
        } else {
            0
        };
        let last_attempt_at = record.last_attempt_at.unwrap_or(record.checked_at);
        let priority = record
            .source_priority
            .unwrap_or_else(|| service_status_source_priority(&record.source));
        statement.execute(params![
            code,
            record.service_date,
            record.status.as_i64(),
            record.checked_at,
            record.source,
            priority,
            Option::<i64>::None,
            record.service_date,
            attempts,
            last_attempt_at,
            Option::<String>::None,
            code,
            record.service_date,
            RunStatus::Unknown.as_i64(),
            RunStatus::Unknown.as_i64()
        ])?;
    }
    Ok(())
}
