//! 快照库的 schema 版本与迁移。

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use train_core::{enrich_snapshot_identity, snapshot_content_hash};

use super::shared::{load_station_codes_on, load_train_nos_on, rebuild_schedules_on};

/// 与 TypeScript `SNAPSHOTS_SCHEMA_VERSION` 保持一致。
pub const SNAPSHOTS_SCHEMA_VERSION: i64 = 12;

fn table_columns(conn: &Connection, table: &str) -> Result<HashSet<String>> {
    let mut statement = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let rows = statement.query_map([], |row| row.get::<_, String>(1))?;
    let mut columns = HashSet::new();
    for row in rows {
        columns.insert(row?);
    }
    Ok(columns)
}

fn add_column(conn: &Connection, table: &str, column: &str, definition: &str) -> Result<()> {
    if table_columns(conn, table)?.contains(column) {
        return Ok(());
    }
    conn.execute_batch(&format!(
        "ALTER TABLE {table} ADD COLUMN {column} {definition}"
    ))?;
    Ok(())
}

fn migrate_to_v1(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS dated_snapshot (
           service_date TEXT PRIMARY KEY,
           text TEXT NOT NULL,
           train_count INTEGER NOT NULL DEFAULT 0,
           data_version TEXT NOT NULL DEFAULT '',
           fetched_at TEXT NOT NULL DEFAULT '',
           source TEXT NOT NULL DEFAULT ''
         );
         CREATE TABLE IF NOT EXISTS train_service_status (
           train_code TEXT NOT NULL,
           service_date TEXT NOT NULL,
           status INTEGER NOT NULL,
           checked_at INTEGER NOT NULL,
           source TEXT NOT NULL DEFAULT '',
           PRIMARY KEY (train_code, service_date)
         );
         CREATE INDEX IF NOT EXISTS train_service_status_checked
           ON train_service_status (checked_at);
         CREATE TABLE IF NOT EXISTS service_day (
           service_date TEXT PRIMARY KEY,
           status TEXT NOT NULL,
           source TEXT NOT NULL DEFAULT '',
           data_version TEXT NOT NULL DEFAULT '',
           train_count INTEGER NOT NULL DEFAULT 0,
           fetched_at TEXT NOT NULL DEFAULT '',
           error TEXT NOT NULL DEFAULT ''
         );
         CREATE TABLE IF NOT EXISTS refresh_job (
           kind TEXT NOT NULL,
           key TEXT NOT NULL,
           service_date TEXT NOT NULL,
           state TEXT NOT NULL,
           priority INTEGER NOT NULL DEFAULT 0,
           attempts INTEGER NOT NULL DEFAULT 0,
           last_error TEXT NOT NULL DEFAULT '',
           not_before INTEGER NOT NULL DEFAULT 0,
           created_at TEXT NOT NULL,
           started_at TEXT NOT NULL DEFAULT '',
           finished_at TEXT NOT NULL DEFAULT '',
           PRIMARY KEY (kind, key)
         );
         CREATE INDEX IF NOT EXISTS refresh_job_due
           ON refresh_job (state, not_before, priority);",
    )?;
    Ok(())
}

fn migrate_to_v2(conn: &Connection) -> Result<()> {
    add_column(
        conn,
        "dated_snapshot",
        "revision",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    add_column(
        conn,
        "dated_snapshot",
        "content_hash",
        "TEXT NOT NULL DEFAULT ''",
    )?;
    add_column(
        conn,
        "train_service_status",
        "snapshot_revision",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    add_column(
        conn,
        "train_service_status",
        "attempts",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    add_column(
        conn,
        "train_service_status",
        "last_attempt_at",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS train_service_status_service
           ON train_service_status (service_date);
         UPDATE dated_snapshot SET revision = 1 WHERE revision = 0;",
    )?;

    let rows: Vec<(String, String)> = {
        let mut statement =
            conn.prepare("SELECT service_date, text FROM dated_snapshot WHERE content_hash = ''")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        let mut rows_out = Vec::new();
        for row in rows {
            rows_out.push(row?);
        }
        rows_out
    };
    for (service_date, text) in rows {
        conn.execute(
            "UPDATE dated_snapshot SET content_hash = ?1 WHERE service_date = ?2",
            params![snapshot_content_hash(&text), service_date],
        )?;
    }
    conn.execute_batch(
        "UPDATE train_service_status
         SET snapshot_revision = 1,
             last_attempt_at = CASE
               WHEN last_attempt_at = 0 THEN checked_at
               ELSE last_attempt_at
             END
         WHERE snapshot_revision = 0
           AND service_date IN (SELECT service_date FROM dated_snapshot);",
    )?;
    Ok(())
}

fn migrate_to_v3(conn: &Connection) -> Result<()> {
    add_column(
        conn,
        "train_service_status",
        "train_no",
        "TEXT NOT NULL DEFAULT ''",
    )?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS train_identity (
           train_code TEXT NOT NULL,
           service_date TEXT NOT NULL,
           train_no TEXT NOT NULL,
           snapshot_revision INTEGER NOT NULL DEFAULT 0,
           checked_at INTEGER NOT NULL,
           source TEXT NOT NULL DEFAULT '',
           PRIMARY KEY (train_code, service_date)
         );
         CREATE INDEX IF NOT EXISTS train_identity_checked
           ON train_identity (checked_at);
         CREATE TABLE IF NOT EXISTS station_identity (
           station_name TEXT PRIMARY KEY,
           telecode TEXT NOT NULL,
           source TEXT NOT NULL DEFAULT '',
           updated_at INTEGER NOT NULL
         );
         UPDATE train_service_status
         SET train_no = COALESCE((
           SELECT i.train_no FROM train_identity i
           WHERE i.train_code = train_service_status.train_code
             AND i.service_date = train_service_status.service_date
         ), '')
         WHERE train_no = '';",
    )?;
    Ok(())
}

fn migrate_to_v4(conn: &Connection) -> Result<()> {
    add_column(
        conn,
        "train_service_status",
        "source_priority",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    conn.execute_batch(
        "UPDATE train_service_status
         SET source_priority = CASE source
           WHEN '12306' THEN 100
           WHEN 'lulutong' THEN 20
           ELSE 0
         END
         WHERE source_priority = 0;",
    )?;
    Ok(())
}

fn migrate_to_v5(conn: &Connection) -> Result<()> {
    add_column(
        conn,
        "dated_snapshot",
        "station_index_revision",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS station_departure (
           service_date TEXT NOT NULL,
           station_name TEXT NOT NULL,
           station_code TEXT NOT NULL DEFAULT '',
           train_code TEXT NOT NULL,
           dep_min INTEGER NOT NULL,
           stop_seq INTEGER NOT NULL DEFAULT 0,
           cancelled INTEGER NOT NULL DEFAULT 0,
           PRIMARY KEY (service_date, station_name, train_code, stop_seq)
         );
         CREATE INDEX IF NOT EXISTS station_departure_query
           ON station_departure (station_name, service_date, dep_min);",
    )?;
    Ok(())
}

fn migrate_to_v6(conn: &Connection) -> Result<()> {
    // 旧正文可能缺少身份元数据；按身份表重写后重新计算内容哈希。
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
    let station_codes = load_station_codes_on(conn)?;
    for service_date in dates {
        let text = conn
            .query_row(
                "SELECT text FROM dated_snapshot WHERE service_date = ?1",
                params![service_date],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        let Some(text) = text else {
            continue;
        };
        let train_nos = load_train_nos_on(conn, &service_date)?;
        let enriched = enrich_snapshot_identity(&text, &train_nos, &station_codes);
        conn.execute(
            "UPDATE dated_snapshot SET text = ?1, content_hash = ?2 WHERE service_date = ?3",
            params![enriched, snapshot_content_hash(&enriched), service_date],
        )?;
    }
    Ok(())
}

fn migrate_to_v7(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS upstream_cache (
           namespace TEXT NOT NULL,
           key TEXT NOT NULL,
           value TEXT NOT NULL,
           fetched_at INTEGER NOT NULL,
           expires_at INTEGER NOT NULL,
           PRIMARY KEY (namespace, key)
         );
         CREATE INDEX IF NOT EXISTS upstream_cache_expiry
           ON upstream_cache (expires_at);",
    )?;
    Ok(())
}

fn migrate_to_v8(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS train_override (
           service_date TEXT NOT NULL,
           train_code TEXT NOT NULL,
           train_no TEXT NOT NULL DEFAULT '',
           text TEXT NOT NULL,
           source TEXT NOT NULL DEFAULT '',
           source_priority INTEGER NOT NULL DEFAULT 0,
           checked_at TEXT NOT NULL DEFAULT '',
           revision INTEGER NOT NULL DEFAULT 1,
           PRIMARY KEY (service_date, train_code)
         );
         CREATE INDEX IF NOT EXISTS train_override_date
           ON train_override (service_date);",
    )?;
    Ok(())
}

fn migrate_to_v9(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS discovery_audit (
           service_date TEXT NOT NULL,
           from_station TEXT NOT NULL,
           to_station TEXT NOT NULL,
           source TEXT NOT NULL,
           runs INTEGER NOT NULL DEFAULT 0,
           cached_runs INTEGER NOT NULL DEFAULT 0,
           queried INTEGER NOT NULL DEFAULT 0,
           candidates INTEGER NOT NULL DEFAULT 0,
           missing INTEGER NOT NULL DEFAULT 0,
           attempted INTEGER NOT NULL DEFAULT 0,
           created INTEGER NOT NULL DEFAULT 0,
           updated INTEGER NOT NULL DEFAULT 0,
           unchanged INTEGER NOT NULL DEFAULT 0,
           skipped INTEGER NOT NULL DEFAULT 0,
           failed INTEGER NOT NULL DEFAULT 0,
           request_failures INTEGER NOT NULL DEFAULT 0,
           budget_skipped INTEGER NOT NULL DEFAULT 0,
           last_remaining INTEGER NOT NULL DEFAULT 0,
           last_at TEXT NOT NULL DEFAULT '',
           PRIMARY KEY (service_date, from_station, to_station, source)
         );
         CREATE INDEX IF NOT EXISTS discovery_audit_date
           ON discovery_audit (service_date);
         CREATE TABLE IF NOT EXISTS discovery_plan_effect (
           service_date TEXT NOT NULL,
           from_station TEXT NOT NULL,
           to_station TEXT NOT NULL,
           runs INTEGER NOT NULL DEFAULT 0,
           plans_before INTEGER NOT NULL DEFAULT 0,
           plans_after INTEGER NOT NULL DEFAULT 0,
           plans_added INTEGER NOT NULL DEFAULT 0,
           improved_runs INTEGER NOT NULL DEFAULT 0,
           unchanged_runs INTEGER NOT NULL DEFAULT 0,
           last_at TEXT NOT NULL DEFAULT '',
           PRIMARY KEY (service_date, from_station, to_station)
         );
         CREATE INDEX IF NOT EXISTS discovery_plan_effect_date
           ON discovery_plan_effect (service_date);",
    )?;
    Ok(())
}

fn migrate_to_v10(conn: &Connection) -> Result<()> {
    for column in [
        "skip_no_train_no",
        "skip_not_in_sequence",
        "skip_sparse_stops",
        "skip_other",
    ] {
        add_column(
            conn,
            "discovery_audit",
            column,
            "INTEGER NOT NULL DEFAULT 0",
        )?;
    }
    Ok(())
}

fn migrate_to_v11(conn: &Connection) -> Result<()> {
    add_column(
        conn,
        "train_identity",
        "source_priority",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    add_column(
        conn,
        "station_identity",
        "source_priority",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    conn.execute_batch(
        "UPDATE train_identity
         SET source_priority = CASE
           WHEN source LIKE '12306%' THEN 100
           WHEN source = 'lulutong' THEN 20
           WHEN source = 'manual' THEN 400
           ELSE 0
         END
         WHERE source_priority = 0;
         UPDATE station_identity
         SET source_priority = CASE
           WHEN source LIKE '12306%' THEN 100
           WHEN source = 'lulutong' THEN 20
           WHEN source = 'manual' THEN 400
           ELSE 0
         END
         WHERE source_priority = 0;
         CREATE TABLE IF NOT EXISTS derived_provenance (
           kind TEXT NOT NULL,
           key TEXT NOT NULL,
           source TEXT NOT NULL,
           source_priority INTEGER NOT NULL DEFAULT 0,
           checked_at TEXT NOT NULL DEFAULT '',
           data_version TEXT NOT NULL DEFAULT '',
           detail TEXT NOT NULL DEFAULT '',
           run_id TEXT NOT NULL DEFAULT '',
           PRIMARY KEY (kind, key)
         );
         CREATE INDEX IF NOT EXISTS derived_provenance_source
           ON derived_provenance (source, source_priority);
         CREATE INDEX IF NOT EXISTS derived_provenance_run
           ON derived_provenance (run_id);
         CREATE TABLE IF NOT EXISTS derived_provenance_state (
           key TEXT PRIMARY KEY,
           fingerprint TEXT NOT NULL,
           updated_at TEXT NOT NULL
         );",
    )?;
    Ok(())
}

fn migrate_to_v12(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS train_schedule (
           service_date TEXT NOT NULL,
           train_code TEXT NOT NULL,
           train_no TEXT NOT NULL DEFAULT '',
           cancelled INTEGER NOT NULL DEFAULT 0,
           data_version TEXT NOT NULL DEFAULT '',
           source TEXT NOT NULL DEFAULT '',
           source_priority INTEGER NOT NULL DEFAULT 0,
           revision INTEGER NOT NULL DEFAULT 0,
           PRIMARY KEY (service_date, train_code)
         );
         CREATE INDEX IF NOT EXISTS train_schedule_date
           ON train_schedule (service_date);
         CREATE TABLE IF NOT EXISTS train_stop (
           service_date TEXT NOT NULL,
           train_code TEXT NOT NULL,
           stop_sequence INTEGER NOT NULL,
           station_name TEXT NOT NULL,
           station_code TEXT NOT NULL DEFAULT '',
           arrival_minutes INTEGER NOT NULL,
           departure_minutes INTEGER NOT NULL,
           PRIMARY KEY (service_date, train_code, stop_sequence)
         );
         CREATE INDEX IF NOT EXISTS train_stop_station
           ON train_stop (station_name, service_date, departure_minutes);
         CREATE INDEX IF NOT EXISTS train_stop_train
           ON train_stop (service_date, train_code);",
    )?;

    let snapshots: Vec<(String, String, String, String, i64)> = {
        let mut statement = conn.prepare(
            "SELECT service_date, text, data_version, source, revision
             FROM dated_snapshot ORDER BY service_date",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)?,
            ))
        })?;
        let mut snapshots = Vec::new();
        for row in rows {
            snapshots.push(row?);
        }
        snapshots
    };
    let station_codes = load_station_codes_on(conn)?;
    for (service_date, text, data_version, source, revision) in snapshots {
        rebuild_schedules_on(
            conn,
            &service_date,
            &text,
            &station_codes,
            &data_version,
            &source,
            revision,
        )?;
    }
    conn.execute_batch("UPDATE dated_snapshot SET station_index_revision = 0;")?;
    Ok(())
}

const SNAPSHOT_MIGRATIONS: [fn(&Connection) -> Result<()>; SNAPSHOTS_SCHEMA_VERSION as usize] = [
    migrate_to_v1,
    migrate_to_v2,
    migrate_to_v3,
    migrate_to_v4,
    migrate_to_v5,
    migrate_to_v6,
    migrate_to_v7,
    migrate_to_v8,
    migrate_to_v9,
    migrate_to_v10,
    migrate_to_v11,
    migrate_to_v12,
];

/// 打开并升级 `snapshots.db`；数据库不存在时自动建库。
///
/// 这是 Rust 服务与 CLI 的唯一建库入口：schema 版本、WAL 与 busy timeout
/// 都与 TypeScript `openSnapshotsDb` 保持一致。
pub fn open_snapshots_db(path: &Path) -> Result<Connection> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("创建快照数据库目录失败：{}", parent.display()))?;
    }
    let conn = Connection::open(path)
        .with_context(|| format!("打开快照数据库失败：{}", path.display()))?;
    conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA busy_timeout = 3000;")?;
    let current: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    for version in current..SNAPSHOTS_SCHEMA_VERSION {
        let transaction = conn.unchecked_transaction()?;
        SNAPSHOT_MIGRATIONS[version as usize](&transaction)?;
        transaction.execute_batch(&format!("PRAGMA user_version = {}", version + 1))?;
        transaction.commit()?;
    }
    Ok(conn)
}

/// 只读打开已存在的 `snapshots.db`，并拒绝跨 schema 版本导出。
///
/// 导出种子不允许触发迁移：源库必须已经是当前 schema，避免只读操作
/// 悄悄改变维护者本机状态。
pub fn open_snapshots_db_read_only(path: &Path) -> Result<Connection> {
    if !path.is_file() {
        bail!("找不到快照数据库：{}", path.display());
    }
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .with_context(|| format!("打开快照数据库失败：{}", path.display()))?;
    conn.execute_batch("PRAGMA busy_timeout = 3000;")?;
    let current: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if current != SNAPSHOTS_SCHEMA_VERSION {
        bail!(
            "快照库 schema 版本为 {current}，导出需要 {SNAPSHOTS_SCHEMA_VERSION}；请先运行一次普通命令完成迁移"
        );
    }
    Ok(conn)
}
