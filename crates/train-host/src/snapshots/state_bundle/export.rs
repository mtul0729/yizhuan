//! 从本机状态库导出完整种子包。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OptionalExtension, params};
use train_core::{SnapshotSource, materialize_snapshot_text, snapshot_content_hash};

use super::jsonl::{
    DatedSnapshotRow, StationIdentityRow, TrainIdentityRow, TrainScheduleRow, TrainStopRow,
    encode_rows,
};
use super::{
    BUNDLE_SCHEMA_VERSION, BundleKind, BundleManifest, BundleTable, DATED_SNAPSHOT_FILE,
    MANIFEST_FILE, STATION_IDENTITY_FILE, TRAIN_IDENTITY_FILE, TRAIN_SCHEDULE_FILE,
    TRAIN_STOP_FILE, bundle_id, sha256_hex,
};
use crate::snapshots::{
    SNAPSHOTS_SCHEMA_VERSION, SqliteSnapshotSource, open_snapshots_db_read_only,
};

/// 导出参数。
#[derive(Debug, Clone)]
pub struct ExportOptions {
    pub profile: BundleKind,
    pub service_date: String,
    pub out: PathBuf,
    pub force: bool,
}

/// 导出结果。
#[derive(Debug, Clone)]
pub struct ExportSummary {
    pub out: PathBuf,
    pub manifest: BundleManifest,
}

/// 从 `db_path` 只读导出种子包，先写临时目录，再整体替换 `out`。
pub async fn export_bundle(db_path: &Path, options: ExportOptions) -> Result<ExportSummary> {
    if options.profile != BundleKind::Seed {
        bail!("候选批次导出尚未实现；当前只支持 --profile seed");
    }
    let service_date = options.service_date.clone();
    let conn = open_snapshots_db_read_only(db_path)?;
    let head = load_dated_snapshot(&conn, &service_date)?;
    let mut schedules = load_schedules(db_path, &service_date)?;
    if schedules.is_empty() {
        bail!("{service_date} 没有结构化车次，无法导出种子");
    }
    schedules.sort_by(|left, right| left.train_code.cmp(&right.train_code));
    let text = materialize_snapshot_text(&service_date, &head.data_version, &schedules);
    let head = DatedSnapshotRow {
        train_count: schedules.len() as i64,
        content_hash: snapshot_content_hash(&text),
        ..head
    };
    let schedule_rows = load_train_schedule_rows(&conn, &service_date)?;
    let stop_rows = load_train_stop_rows(&conn, &service_date)?;
    let train_identity_rows = load_train_identity_rows(&conn, &service_date)?;
    let station_rows = load_station_identity_rows(&conn)?;
    validate_rows(&schedule_rows, &stop_rows, &head, schedules.len())?;
    drop(conn);

    let dated_bytes = encode_rows(std::slice::from_ref(&head))?;
    let schedule_bytes = encode_rows(&schedule_rows)?;
    let stop_bytes = encode_rows(&stop_rows)?;
    let train_identity_bytes = encode_rows(&train_identity_rows)?;
    let station_bytes = encode_rows(&station_rows)?;
    let files = [
        (
            "station_identity",
            STATION_IDENTITY_FILE,
            station_bytes,
            station_rows.len(),
        ),
        ("dated_snapshot", DATED_SNAPSHOT_FILE, dated_bytes, 1),
        (
            "train_schedule",
            TRAIN_SCHEDULE_FILE,
            schedule_bytes,
            schedule_rows.len(),
        ),
        ("train_stop", TRAIN_STOP_FILE, stop_bytes, stop_rows.len()),
        (
            "train_identity",
            TRAIN_IDENTITY_FILE,
            train_identity_bytes,
            train_identity_rows.len(),
        ),
    ];
    let mut tables = Vec::with_capacity(files.len());
    for (name, file, bytes, rows) in &files {
        tables.push(BundleTable {
            name: (*name).to_string(),
            file: (*file).to_string(),
            rows: *rows as u64,
            size: bytes.len() as u64,
            sha256: sha256_hex(bytes),
        });
    }
    let manifest = BundleManifest {
        bundle_schema_version: BUNDLE_SCHEMA_VERSION,
        state_schema_version: SNAPSHOTS_SCHEMA_VERSION,
        kind: BundleKind::Seed,
        bundle_id: bundle_id(&tables),
        base_bundle_id: None,
        generated_at: jiff::Timestamp::now().to_string(),
        data_version: head.data_version.clone(),
        service_date: service_date.clone(),
        tables,
    };

    let temp = temp_dir(&options.out);
    if tokio::fs::try_exists(&temp).await? {
        tokio::fs::remove_dir_all(&temp).await?;
    }
    tokio::fs::create_dir_all(&temp).await?;
    let result = write_bundle(&temp, &manifest, &files).await;
    if let Err(error) = result {
        let _ = tokio::fs::remove_dir_all(&temp).await;
        return Err(error);
    }
    replace_output_dir(&temp, &options.out, options.force).await?;
    Ok(ExportSummary {
        out: options.out,
        manifest,
    })
}

async fn write_bundle(
    dir: &Path,
    manifest: &BundleManifest,
    files: &[(&str, &str, Vec<u8>, usize)],
) -> Result<()> {
    for (_, file, bytes, _) in files {
        let path = dir.join(file);
        tokio::fs::write(&path, bytes)
            .await
            .with_context(|| format!("写入种子文件失败：{}", path.display()))?;
    }
    let manifest_path = dir.join(MANIFEST_FILE);
    let mut bytes = serde_json::to_vec_pretty(manifest)?;
    bytes.push(b'\n');
    tokio::fs::write(&manifest_path, bytes)
        .await
        .with_context(|| format!("写入种子清单失败：{}", manifest_path.display()))?;
    Ok(())
}

fn load_dated_snapshot(conn: &Connection, service_date: &str) -> Result<DatedSnapshotRow> {
    conn.query_row(
        "SELECT service_date, train_count, data_version, fetched_at, source, revision, content_hash
         FROM dated_snapshot WHERE service_date = ?1",
        params![service_date],
        |row| {
            Ok(DatedSnapshotRow {
                service_date: row.get(0)?,
                train_count: row.get(1)?,
                data_version: row.get(2)?,
                fetched_at: row.get(3)?,
                source: row.get(4)?,
                revision: row.get(5)?,
                content_hash: row.get(6)?,
            })
        },
    )
    .optional()?
    .with_context(|| format!("快照库里没有服务日 {service_date}"))
}

fn load_schedules(db_path: &Path, service_date: &str) -> Result<Vec<train_core::SnapshotSchedule>> {
    let source = SqliteSnapshotSource::open(db_path)?;
    let mut records = source
        .read_window(service_date, service_date)
        .map_err(anyhow::Error::msg)?;
    let record = records
        .pop()
        .with_context(|| format!("快照库里没有服务日 {service_date}"))?;
    Ok(record.schedules)
}

fn load_train_schedule_rows(
    conn: &Connection,
    service_date: &str,
) -> Result<Vec<TrainScheduleRow>> {
    let mut statement = conn.prepare(
        "SELECT service_date, train_code, train_no, cancelled, data_version,
                source, source_priority, revision
         FROM train_schedule WHERE service_date = ?1 ORDER BY train_code",
    )?;
    let rows = statement.query_map(params![service_date], |row| {
        Ok(TrainScheduleRow {
            service_date: row.get(0)?,
            train_code: row.get(1)?,
            train_no: row.get(2)?,
            cancelled: row.get(3)?,
            data_version: row.get(4)?,
            source: row.get(5)?,
            source_priority: row.get(6)?,
            revision: row.get(7)?,
        })
    })?;
    let mut result = Vec::new();
    for row in rows {
        result.push(row?);
    }
    Ok(result)
}

fn load_train_stop_rows(conn: &Connection, service_date: &str) -> Result<Vec<TrainStopRow>> {
    let mut statement = conn.prepare(
        "SELECT service_date, train_code, stop_sequence, station_name, station_code,
                arrival_minutes, departure_minutes
         FROM train_stop WHERE service_date = ?1 ORDER BY train_code, stop_sequence",
    )?;
    let rows = statement.query_map(params![service_date], |row| {
        Ok(TrainStopRow {
            service_date: row.get(0)?,
            train_code: row.get(1)?,
            stop_sequence: row.get(2)?,
            station_name: row.get(3)?,
            station_code: row.get(4)?,
            arrival_minutes: row.get(5)?,
            departure_minutes: row.get(6)?,
        })
    })?;
    let mut result = Vec::new();
    for row in rows {
        result.push(row?);
    }
    Ok(result)
}

fn load_train_identity_rows(
    conn: &Connection,
    service_date: &str,
) -> Result<Vec<TrainIdentityRow>> {
    let mut statement = conn.prepare(
        "SELECT train_code, service_date, train_no, checked_at, source, source_priority
         FROM train_identity WHERE service_date = ?1 ORDER BY train_code",
    )?;
    let rows = statement.query_map(params![service_date], |row| {
        Ok(TrainIdentityRow {
            train_code: row.get(0)?,
            service_date: row.get(1)?,
            train_no: row.get(2)?,
            checked_at: row.get(3)?,
            source: row.get(4)?,
            source_priority: row.get(5)?,
        })
    })?;
    let mut result = Vec::new();
    for row in rows {
        result.push(row?);
    }
    Ok(result)
}

fn load_station_identity_rows(conn: &Connection) -> Result<Vec<StationIdentityRow>> {
    let mut statement = conn.prepare(
        "SELECT station_name, telecode, source, updated_at, source_priority
         FROM station_identity ORDER BY station_name",
    )?;
    let rows = statement.query_map([], |row| {
        Ok(StationIdentityRow {
            station_name: row.get(0)?,
            telecode: row.get(1)?,
            source: row.get(2)?,
            updated_at: row.get(3)?,
            source_priority: row.get(4)?,
        })
    })?;
    let mut result = Vec::new();
    for row in rows {
        result.push(row?);
    }
    Ok(result)
}

fn validate_rows(
    schedules: &[TrainScheduleRow],
    stops: &[TrainStopRow],
    head: &DatedSnapshotRow,
    expected_count: usize,
) -> Result<()> {
    if schedules.len() != expected_count {
        bail!(
            "结构化车次数量不一致：表行 {}，解析结果 {expected_count}",
            schedules.len()
        );
    }
    if head.train_count != expected_count as i64 {
        bail!(
            "dated_snapshot.train_count 与结构化车次不一致：{} vs {expected_count}",
            head.train_count
        );
    }
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for stop in stops {
        *counts.entry(stop.train_code.as_str()).or_default() += 1;
    }
    for schedule in schedules {
        let count = counts
            .get(schedule.train_code.as_str())
            .copied()
            .unwrap_or(0);
        if count < 2 {
            bail!(
                "车次 {} 只有 {count} 个停站，无法导出为种子",
                schedule.train_code
            );
        }
    }
    Ok(())
}

fn temp_dir(out: &Path) -> PathBuf {
    let name = out
        .file_name()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| "state".to_string());
    out.with_file_name(format!(
        ".{name}.tmp-{}-{}",
        std::process::id(),
        jiff::Timestamp::now().as_millisecond()
    ))
}

async fn replace_output_dir(temp: &Path, out: &Path, force: bool) -> Result<()> {
    if tokio::fs::try_exists(out).await? {
        let metadata = tokio::fs::metadata(out).await?;
        if !metadata.is_dir() {
            bail!("输出路径不是目录：{}", out.display());
        }
        let mut entries = tokio::fs::read_dir(out).await?;
        if entries.next_entry().await?.is_some() && !force {
            bail!("输出目录非空：{}；加 --force 覆盖", out.display());
        }
        tokio::fs::remove_dir_all(out).await?;
    }
    if let Some(parent) = out.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    tokio::fs::rename(temp, out)
        .await
        .with_context(|| format!("替换种子目录失败：{}", out.display()))?;
    Ok(())
}
