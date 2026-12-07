//! 从本机状态库导出完整种子或候选增量。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OptionalExtension, params};
use train_core::{
    SnapshotSource, is_telecode, is_valid_train_no, materialize_snapshot_text,
    normalize_train_block, parse_snapshot_schedules, snapshot_content_hash,
};

use super::jsonl::{
    DatedSnapshotRow, StationIdentityRow, TrainIdentityRow, TrainOverrideRow, TrainScheduleRow,
    TrainStopRow, encode_rows,
};
use super::load::load_bundle;
use super::{
    BUNDLE_SCHEMA_VERSION, BundleFile, BundleKind, BundleManifest, BundleTable, CANDIDATE_TABLES,
    DATED_SNAPSHOT_FILE, MANIFEST_FILE, STATION_IDENTITY_FILE, TRAIN_IDENTITY_FILE,
    TRAIN_OVERRIDE_FILE, TRAIN_SCHEDULE_FILE, TRAIN_STOP_FILE, bundle_id, sha256_hex,
};
use crate::snapshots::{
    SNAPSHOTS_SCHEMA_VERSION, SqliteSnapshotSource, open_snapshots_db_read_only,
};

/// 导出参数。
#[derive(Debug, Clone)]
pub struct ExportOptions {
    pub profile: BundleKind,
    pub service_date: String,
    /// 状态库与静态参考文件所在的数据目录
    pub data_dir: PathBuf,
    pub out: PathBuf,
    pub force: bool,
    pub base: Option<PathBuf>,
    /// 额外导出 `base/` 静态参考文件，形成可分享的完整数据包
    pub with_base: bool,
}

/// 导出结果。
#[derive(Debug, Clone)]
pub struct ExportSummary {
    pub out: PathBuf,
    pub manifest: BundleManifest,
}

/// 从 `db_path` 只读导出种子包，先写临时目录，再整体替换 `out`。
pub async fn export_bundle(db_path: &Path, options: ExportOptions) -> Result<ExportSummary> {
    match options.profile {
        BundleKind::Seed => export_seed(db_path, options).await,
        BundleKind::Candidate => export_candidate(db_path, options).await,
    }
}

async fn export_seed(db_path: &Path, options: ExportOptions) -> Result<ExportSummary> {
    if options.base.is_some() {
        bail!("--base 只用于 --profile candidate");
    }
    if options.with_base {
        validate_base_source(&options.data_dir).await?;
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
    if options.with_base {
        let base = crate::manifest::read_timetable_header(&options.data_dir).await?;
        if base.data_version != manifest.data_version || base.service_date != manifest.service_date
        {
            bail!(
                "--with-base 的静态数据与快照不一致：base {}/{}，快照 {}/{}。先更新数据目录再导出。",
                base.data_version,
                base.service_date,
                manifest.data_version,
                manifest.service_date
            );
        }
    }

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
    if options.with_base {
        let result = write_base(&temp, &options.data_dir).await;
        if let Err(error) = result {
            let _ = tokio::fs::remove_dir_all(&temp).await;
            return Err(error);
        }
    }
    replace_output_dir(&temp, &options.out, options.force).await?;
    Ok(ExportSummary {
        out: options.out,
        manifest,
    })
}

async fn export_candidate(db_path: &Path, options: ExportOptions) -> Result<ExportSummary> {
    if options.with_base {
        bail!("--with-base 只用于 --profile seed");
    }
    let base_dir = options
        .base
        .as_deref()
        .context("--profile candidate 需要 --base <种子目录>")?;
    let (base_manifest, base_tables) = load_bundle(base_dir).await?;
    if base_manifest.kind != BundleKind::Seed {
        bail!(
            "候选批次的 --base 必须指向完整种子，不能是 {}",
            base_manifest.kind.as_str()
        );
    }

    let service_date = options.service_date.clone();
    let conn = open_snapshots_db_read_only(db_path)?;
    let data_version = load_data_version(&conn, &service_date)?
        .unwrap_or_else(|| base_manifest.data_version.clone());
    let all_station_rows = load_station_identity_rows(&conn)?;
    let station_rows =
        candidate_station_rows(all_station_rows.clone(), &base_tables.station_identity);
    let train_identity_rows = candidate_train_identity_rows(
        load_train_identity_rows(&conn, &service_date)?,
        &base_tables.train_identity,
    );
    let station_codes = station_codes(&base_tables.station_identity, &all_station_rows);
    let train_override_rows = candidate_override_rows(
        load_train_override_rows(&conn, &service_date)?,
        &service_date,
        &station_codes,
    );
    drop(conn);

    let station_bytes = encode_rows(&station_rows)?;
    let train_identity_bytes = encode_rows(&train_identity_rows)?;
    let override_bytes = encode_rows(&train_override_rows)?;
    let files = [
        (
            "station_identity",
            STATION_IDENTITY_FILE,
            station_bytes,
            station_rows.len(),
        ),
        (
            "train_identity",
            TRAIN_IDENTITY_FILE,
            train_identity_bytes,
            train_identity_rows.len(),
        ),
        (
            "train_override",
            TRAIN_OVERRIDE_FILE,
            override_bytes,
            train_override_rows.len(),
        ),
    ];
    debug_assert_eq!(
        files
            .iter()
            .map(|(name, _, _, _)| *name)
            .collect::<Vec<_>>(),
        CANDIDATE_TABLES
    );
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
        kind: BundleKind::Candidate,
        bundle_id: bundle_id(&tables),
        base_bundle_id: Some(base_manifest.bundle_id),
        generated_at: jiff::Timestamp::now().to_string(),
        data_version,
        service_date,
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

pub(super) async fn write_bundle(
    dir: &Path,
    manifest: &BundleManifest,
    files: &[BundleFile],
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

fn load_train_override_rows(
    conn: &Connection,
    service_date: &str,
) -> Result<Vec<TrainOverrideRow>> {
    let mut statement = conn.prepare(
        "SELECT service_date, train_code, train_no, text, source, source_priority,
                checked_at, revision
         FROM train_override WHERE service_date = ?1 ORDER BY train_code",
    )?;
    let rows = statement.query_map(params![service_date], |row| {
        Ok(TrainOverrideRow {
            service_date: row.get(0)?,
            train_code: row.get(1)?,
            train_no: row.get(2)?,
            text: row.get(3)?,
            source: row.get(4)?,
            source_priority: row.get(5)?,
            checked_at: row.get(6)?,
            revision: row.get(7)?,
        })
    })?;
    let mut result = Vec::new();
    for row in rows {
        result.push(row?);
    }
    Ok(result)
}

fn load_data_version(conn: &Connection, service_date: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT data_version FROM dated_snapshot WHERE service_date = ?1",
            params![service_date],
            |row| row.get(0),
        )
        .optional()?)
}

fn candidate_station_rows(
    rows: Vec<StationIdentityRow>,
    base_rows: &[StationIdentityRow],
) -> Vec<StationIdentityRow> {
    let base: HashMap<&str, &str> = base_rows
        .iter()
        .map(|row| (row.station_name.as_str(), row.telecode.as_str()))
        .collect();
    rows.into_iter()
        .filter(|row| {
            !row.station_name.trim().is_empty()
                && is_telecode(&row.telecode)
                && row.updated_at > 0
                && high_confidence_source(&row.source)
                && row.source_priority >= 20
                && base
                    .get(row.station_name.as_str())
                    .is_none_or(|telecode| *telecode != row.telecode)
        })
        .collect()
}

fn candidate_train_identity_rows(
    rows: Vec<TrainIdentityRow>,
    base_rows: &[TrainIdentityRow],
) -> Vec<TrainIdentityRow> {
    let base: HashMap<(&str, &str), &TrainIdentityRow> = base_rows
        .iter()
        .map(|row| ((row.train_code.as_str(), row.service_date.as_str()), row))
        .collect();
    rows.into_iter()
        .filter(|row| {
            !row.train_code.trim().is_empty()
                && is_valid_train_no(&row.train_no)
                && row.checked_at > 0
                && high_confidence_source(&row.source)
                && row.source_priority >= 100
                && base
                    .get(&(row.train_code.as_str(), row.service_date.as_str()))
                    .is_none_or(|previous| {
                        previous.train_no != row.train_no || previous.checked_at < row.checked_at
                    })
        })
        .collect()
}

fn candidate_override_rows(
    rows: Vec<TrainOverrideRow>,
    service_date: &str,
    station_codes: &HashMap<String, String>,
) -> Vec<TrainOverrideRow> {
    rows.into_iter()
        .filter_map(|row| {
            if !high_confidence_source(&row.source)
                || row.source_priority < 100
                || row.revision < 1
                || row.checked_at.trim().is_empty()
                || (!row.train_no.is_empty() && !is_valid_train_no(&row.train_no))
            {
                return None;
            }
            let text = normalize_train_block(&row.text);
            let parsed = parse_snapshot_schedules(service_date, &text, station_codes);
            if parsed.len() != 1
                || parsed[0].stops.len() < 2
                || !parsed[0]
                    .train_code
                    .eq_ignore_ascii_case(row.train_code.trim())
            {
                return None;
            }
            Some(TrainOverrideRow { text, ..row })
        })
        .collect()
}

/// 当前没有记录“路路通已交叉核验”的字段，因此候选只接受人工与 12306。
fn high_confidence_source(source: &str) -> bool {
    source == "manual" || source.starts_with("12306")
}

fn station_codes(
    base_rows: &[StationIdentityRow],
    candidate_rows: &[StationIdentityRow],
) -> HashMap<String, String> {
    base_rows
        .iter()
        .chain(candidate_rows)
        .map(|row| (row.station_name.clone(), row.telecode.clone()))
        .collect()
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

pub(super) fn temp_dir(out: &Path) -> PathBuf {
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

async fn validate_base_source(data_dir: &Path) -> Result<()> {
    for name in crate::manifest::BASE_DATA_FILES {
        let path = data_dir.join(name);
        if crate::manifest::OPTIONAL_BASE_DATA_FILES.contains(&name) && !path.is_file() {
            continue;
        }
        if !tokio::fs::metadata(&path)
            .await
            .map(|m| m.is_file())
            .unwrap_or(false)
        {
            bail!("--with-base 需要 {name}：{}", path.display());
        }
    }
    Ok(())
}

/// 把静态参考文件复制到 `<bundle>/base/`，并重新生成数据清单。
async fn write_base(bundle_dir: &Path, data_dir: &Path) -> Result<()> {
    let base_dir = bundle_dir.join("base");
    tokio::fs::create_dir_all(&base_dir).await?;
    for name in crate::manifest::BASE_DATA_FILES {
        let source = data_dir.join(name);
        if crate::manifest::OPTIONAL_BASE_DATA_FILES.contains(&name) && !source.is_file() {
            continue;
        }
        let target = base_dir.join(name);
        tokio::fs::copy(&source, &target)
            .await
            .with_context(|| format!("复制静态数据失败：{}", source.display()))?;
    }
    crate::manifest::write(&base_dir).await?;
    Ok(())
}

pub(super) async fn replace_output_dir(temp: &Path, out: &Path, force: bool) -> Result<()> {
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
