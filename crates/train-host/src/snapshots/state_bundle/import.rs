//! 把状态种子包导入空状态库。

use std::collections::{BTreeMap, HashSet};
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, params};
use train_core::{
    SnapshotSchedule, SnapshotStop, is_iso_date, materialize_snapshot_text, snapshot_content_hash,
};

use super::jsonl::{
    DatedSnapshotRow, DerivedProvenanceRow, StationIdentityRow, TrainIdentityRow, TrainOverrideRow,
    TrainScheduleRow, TrainStopRow, decode_rows,
};
use super::{
    BUNDLE_SCHEMA_VERSION, BundleKind, BundleManifest, MANIFEST_FILE, OPTIONAL_TABLES, SEED_TABLES,
    bundle_id, sha256_hex, table_file, validate_bundle_id,
};
use crate::snapshots::{SNAPSHOTS_SCHEMA_VERSION, open_snapshots_db};

/// 导入结果。
#[derive(Debug, Clone)]
pub struct ImportSummary {
    pub db: PathBuf,
    pub manifest: BundleManifest,
    pub table_rows: Vec<(String, u64)>,
    pub station_departure_rows: usize,
    pub text_bytes: usize,
}

#[derive(Default)]
struct BundleTables {
    station_identity: Vec<StationIdentityRow>,
    dated_snapshot: Vec<DatedSnapshotRow>,
    train_schedule: Vec<TrainScheduleRow>,
    train_stop: Vec<TrainStopRow>,
    train_identity: Vec<TrainIdentityRow>,
    train_override: Vec<TrainOverrideRow>,
    derived_provenance: Vec<DerivedProvenanceRow>,
}

/// 读取并校验种子包，然后在空库中事务性写入。
pub async fn import_bundle(bundle_dir: &Path, db_path: &Path) -> Result<ImportSummary> {
    let manifest = load_manifest(bundle_dir).await?;
    validate_manifest(&manifest)?;
    let tables = load_tables(bundle_dir, &manifest).await?;
    let schedules = validate_tables(&tables, &manifest)?;
    let dated = tables
        .dated_snapshot
        .first()
        .context("种子缺少 dated_snapshot 记录")?;
    let text = materialize_snapshot_text(&dated.service_date, &dated.data_version, &schedules);

    let mut conn = open_snapshots_db(db_path)?;
    ensure_empty(&conn)?;
    let transaction = conn.transaction()?;
    insert_station_identity(&transaction, &tables.station_identity)?;
    insert_dated_snapshot(&transaction, dated, &text)?;
    insert_train_schedule(&transaction, &tables.train_schedule)?;
    insert_train_stop(&transaction, &tables.train_stop)?;
    insert_train_identity(&transaction, &tables.train_identity, dated.revision)?;
    insert_train_override(&transaction, &tables.train_override)?;
    insert_derived_provenance(&transaction, &tables.derived_provenance)?;
    let station_codes = super::super::shared::load_station_codes_on(&transaction)?;
    super::super::shared::rebuild_station_index_on(
        &transaction,
        &dated.service_date,
        dated.revision,
        &station_codes,
    )?;
    let station_departure_rows: i64 = transaction.query_row(
        "SELECT count(*) FROM station_departure WHERE service_date = ?1",
        params![dated.service_date],
        |row| row.get(0),
    )?;
    transaction.commit()?;

    Ok(ImportSummary {
        db: db_path.to_path_buf(),
        table_rows: manifest
            .tables
            .iter()
            .map(|table| (table.name.clone(), table.rows))
            .collect(),
        manifest,
        station_departure_rows: station_departure_rows.max(0) as usize,
        text_bytes: text.len(),
    })
}

async fn load_manifest(bundle_dir: &Path) -> Result<BundleManifest> {
    let path = bundle_dir.join(MANIFEST_FILE);
    let bytes = tokio::fs::read(&path)
        .await
        .with_context(|| format!("读取种子清单失败：{}", path.display()))?;
    serde_json::from_slice(&bytes).with_context(|| format!("解析种子清单失败：{}", path.display()))
}

fn validate_manifest(manifest: &BundleManifest) -> Result<()> {
    if manifest.bundle_schema_version != BUNDLE_SCHEMA_VERSION {
        bail!(
            "不支持的 bundleSchemaVersion：{}（当前 {BUNDLE_SCHEMA_VERSION}）",
            manifest.bundle_schema_version
        );
    }
    if manifest.state_schema_version != SNAPSHOTS_SCHEMA_VERSION {
        bail!(
            "不支持的 stateSchemaVersion：{}（当前 {SNAPSHOTS_SCHEMA_VERSION}）",
            manifest.state_schema_version
        );
    }
    if manifest.kind != BundleKind::Seed {
        bail!("候选批次导入尚未实现；当前只支持 kind=seed");
    }
    if !is_iso_date(&manifest.service_date) {
        bail!(
            "serviceDate 需要 YYYY-MM-DD，收到 {}",
            manifest.service_date
        );
    }
    if manifest.data_version.trim().is_empty() {
        bail!("manifest 缺少 dataVersion");
    }
    if manifest.generated_at.trim().is_empty() {
        bail!("manifest 缺少 generatedAt");
    }
    validate_bundle_id(&manifest.bundle_id)?;
    if let Some(base) = &manifest.base_bundle_id {
        validate_bundle_id(base)?;
    }
    let mut names = HashSet::new();
    for table in &manifest.tables {
        if !names.insert(table.name.as_str()) {
            bail!("manifest 重复列出表 {}", table.name);
        }
        let Some(expected_file) = table_file(&table.name) else {
            bail!("manifest 含未知表 {}", table.name);
        };
        if table.file != expected_file {
            bail!(
                "表 {} 的文件名应为 {expected_file}，收到 {}",
                table.name,
                table.file
            );
        }
        if !safe_relative_path(&table.file) {
            bail!("表文件路径必须是相对路径：{}", table.file);
        }
        if table.sha256.len() != 64 || !table.sha256.chars().all(|ch| ch.is_ascii_hexdigit()) {
            bail!("表 {} 的 sha256 不是 64 位十六进制", table.name);
        }
    }
    for required in SEED_TABLES {
        if !names.contains(required) {
            bail!("种子缺少必需表 {required}");
        }
    }
    let expected = bundle_id(&manifest.tables);
    if manifest.bundle_id != expected {
        bail!(
            "bundleId 与表哈希不一致：清单 {}，计算 {expected}",
            manifest.bundle_id
        );
    }
    Ok(())
}

fn safe_relative_path(value: &str) -> bool {
    let path = Path::new(value);
    !path.is_absolute()
        && path
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
}

async fn load_tables(bundle_dir: &Path, manifest: &BundleManifest) -> Result<BundleTables> {
    let mut tables = BundleTables::default();
    for meta in &manifest.tables {
        let path = bundle_dir.join(&meta.file);
        let bytes = tokio::fs::read(&path)
            .await
            .with_context(|| format!("读取种子文件失败：{}", path.display()))?;
        if bytes.len() as u64 != meta.size {
            bail!(
                "{} 大小不符：清单 {}，实际 {}",
                meta.file,
                meta.size,
                bytes.len()
            );
        }
        let actual = sha256_hex(&bytes);
        if actual != meta.sha256 {
            bail!("{} 的 SHA-256 与清单不一致", meta.file);
        }
        match meta.name.as_str() {
            "station_identity" => {
                tables.station_identity = decode_rows(&bytes, "station_identity")?;
            }
            "dated_snapshot" => {
                tables.dated_snapshot = decode_rows(&bytes, "dated_snapshot")?;
            }
            "train_schedule" => {
                tables.train_schedule = decode_rows(&bytes, "train_schedule")?;
            }
            "train_stop" => {
                tables.train_stop = decode_rows(&bytes, "train_stop")?;
            }
            "train_identity" => {
                tables.train_identity = decode_rows(&bytes, "train_identity")?;
            }
            "train_override" => {
                tables.train_override = decode_rows(&bytes, "train_override")?;
            }
            "derived_provenance" => {
                tables.derived_provenance = decode_rows(&bytes, "derived_provenance")?;
            }
            other => bail!("未知表 {other}"),
        }
        let actual_rows = match meta.name.as_str() {
            "station_identity" => tables.station_identity.len(),
            "dated_snapshot" => tables.dated_snapshot.len(),
            "train_schedule" => tables.train_schedule.len(),
            "train_stop" => tables.train_stop.len(),
            "train_identity" => tables.train_identity.len(),
            "train_override" => tables.train_override.len(),
            "derived_provenance" => tables.derived_provenance.len(),
            _ => 0,
        };
        if actual_rows as u64 != meta.rows {
            bail!(
                "{} 行数不符：清单 {}，实际 {actual_rows}",
                meta.file,
                meta.rows
            );
        }
    }
    for optional in OPTIONAL_TABLES {
        if !manifest.tables.iter().any(|table| table.name == optional) {
            match optional {
                "train_override" => tables.train_override.clear(),
                "derived_provenance" => tables.derived_provenance.clear(),
                _ => {}
            }
        }
    }
    Ok(tables)
}

fn validate_tables(
    tables: &BundleTables,
    manifest: &BundleManifest,
) -> Result<Vec<SnapshotSchedule>> {
    let date = manifest.service_date.as_str();
    if tables.dated_snapshot.len() != 1 {
        bail!(
            "完整种子必须且只能包含一个 dated_snapshot，实际 {}",
            tables.dated_snapshot.len()
        );
    }
    let dated = &tables.dated_snapshot[0];
    if dated.service_date != date {
        bail!(
            "dated_snapshot.service_date 与 manifest 不一致：{} vs {date}",
            dated.service_date
        );
    }
    if dated.data_version != manifest.data_version {
        bail!("dated_snapshot.data_version 与 manifest 不一致");
    }
    if dated.train_count < 0 || dated.revision < 0 {
        bail!("dated_snapshot.train_count / revision 不能为负数");
    }
    if dated.content_hash.len() != 64
        || !dated.content_hash.chars().all(|ch| ch.is_ascii_hexdigit())
    {
        bail!("dated_snapshot.content_hash 不是 64 位十六进制");
    }

    let mut stations = HashSet::new();
    for row in &tables.station_identity {
        if row.station_name.trim().is_empty() {
            bail!("station_identity 含空站名");
        }
        if !valid_telecode(&row.telecode) {
            bail!("station_identity 站 {} 的电报码不合法", row.station_name);
        }
        if row.updated_at < 0 || row.source_priority < 0 {
            bail!("station_identity 站 {} 的数值字段为负", row.station_name);
        }
        if !stations.insert(row.station_name.as_str()) {
            bail!("station_identity 重复主键：{}", row.station_name);
        }
    }

    let mut schedules = HashSet::new();
    for row in &tables.train_schedule {
        if row.service_date != date {
            bail!("train_schedule 含非基线日记录：{}", row.train_code);
        }
        if row.train_code.trim().is_empty() {
            bail!("train_schedule 含空车次");
        }
        if row.cancelled != 0 && row.cancelled != 1 {
            bail!(
                "train_schedule {} 的 cancelled 必须是 0 或 1",
                row.train_code
            );
        }
        if row.source_priority < 0 || row.revision < 0 {
            bail!("train_schedule {} 的数值字段为负", row.train_code);
        }
        if !schedules.insert(row.train_code.as_str()) {
            bail!("train_schedule 重复主键：{}", row.train_code);
        }
    }
    if dated.train_count as usize != tables.train_schedule.len() {
        bail!(
            "dated_snapshot.train_count 与 train_schedule 行数不一致：{} vs {}",
            dated.train_count,
            tables.train_schedule.len()
        );
    }

    let mut stop_keys = HashSet::new();
    let mut stop_counts: BTreeMap<&str, Vec<i64>> = BTreeMap::new();
    for row in &tables.train_stop {
        if row.service_date != date {
            bail!("train_stop 含非基线日记录：{}", row.train_code);
        }
        if row.train_code.trim().is_empty() || row.station_name.trim().is_empty() {
            bail!("train_stop 含空车次或空站名");
        }
        if !schedules.contains(row.train_code.as_str()) {
            bail!("train_stop 引用了不存在的车次 {}", row.train_code);
        }
        if row.stop_sequence < 0 {
            bail!("train_stop {} 的 stop_sequence 为负", row.train_code);
        }
        if row.arrival_minutes < 0 || row.departure_minutes < 0 {
            bail!("train_stop {} 的分钟数为负", row.train_code);
        }
        if row.arrival_minutes > 10_080 || row.departure_minutes > 10_080 {
            bail!("train_stop {} 的分钟数超出合理范围", row.train_code);
        }
        if !row.station_code.is_empty() && !valid_telecode(&row.station_code) {
            bail!("train_stop {} 的电报码不合法", row.train_code);
        }
        if !stop_keys.insert((row.train_code.as_str(), row.stop_sequence)) {
            bail!(
                "train_stop 重复主键：{} #{}",
                row.train_code,
                row.stop_sequence
            );
        }
        stop_counts
            .entry(row.train_code.as_str())
            .or_default()
            .push(row.stop_sequence);
    }
    for code in schedules {
        let Some(sequences) = stop_counts.get(code) else {
            bail!("车次 {code} 没有停站");
        };
        if sequences.len() < 2 {
            bail!("车次 {code} 少于两个停站");
        }
        let mut sorted = sequences.clone();
        sorted.sort_unstable();
        for (index, sequence) in sorted.iter().enumerate() {
            if *sequence != index as i64 {
                bail!("车次 {code} 的停站序号必须从 0 连续递增");
            }
        }
    }

    let mut identities = HashSet::new();
    for row in &tables.train_identity {
        if row.service_date != date {
            bail!("train_identity 含非基线日记录：{}", row.train_code);
        }
        if row.train_code.trim().is_empty() {
            bail!("train_identity 含空车次");
        }
        if row.checked_at < 0 || row.source_priority < 0 {
            bail!("train_identity {} 的数值字段为负", row.train_code);
        }
        if !identities.insert((row.train_code.as_str(), row.service_date.as_str())) {
            bail!("train_identity 重复主键：{}", row.train_code);
        }
    }

    let mut overrides = HashSet::new();
    for row in &tables.train_override {
        if row.service_date != date {
            bail!("train_override 含非基线日记录：{}", row.train_code);
        }
        if row.train_code.trim().is_empty() || row.text.trim().is_empty() {
            bail!("train_override 含空车次或空正文");
        }
        if row.source_priority < 0 || row.revision < 1 {
            bail!("train_override {} 的数值字段不合法", row.train_code);
        }
        if !overrides.insert((row.train_code.as_str(), row.service_date.as_str())) {
            bail!("train_override 重复主键：{}", row.train_code);
        }
    }

    let mut provenance = HashSet::new();
    for row in &tables.derived_provenance {
        if row.kind.trim().is_empty() || row.key.trim().is_empty() {
            bail!("derived_provenance 含空 kind 或 key");
        }
        if row.source_priority < 0 {
            bail!("derived_provenance {} / {} 的优先级为负", row.kind, row.key);
        }
        if !provenance.insert((row.kind.as_str(), row.key.as_str())) {
            bail!("derived_provenance 重复主键：{} / {}", row.kind, row.key);
        }
    }

    let schedules = build_schedules(tables, date)?;
    let text = materialize_snapshot_text(date, &dated.data_version, &schedules);
    let actual_hash = snapshot_content_hash(&text);
    if actual_hash != dated.content_hash {
        bail!(
            "dated_snapshot.content_hash 与表行物化结果不一致：清单 {}，计算 {actual_hash}",
            dated.content_hash
        );
    }
    Ok(schedules)
}

fn build_schedules(tables: &BundleTables, date: &str) -> Result<Vec<SnapshotSchedule>> {
    let mut schedules: BTreeMap<String, SnapshotSchedule> = BTreeMap::new();
    for row in &tables.train_schedule {
        schedules.insert(
            row.train_code.clone(),
            SnapshotSchedule {
                service_date: date.to_string(),
                train_code: row.train_code.clone(),
                train_no: row.train_no.clone(),
                cancelled: row.cancelled != 0,
                stops: Vec::new(),
            },
        );
    }
    let mut stops: Vec<&TrainStopRow> = tables.train_stop.iter().collect();
    stops.sort_by(|left, right| {
        left.train_code
            .cmp(&right.train_code)
            .then(left.stop_sequence.cmp(&right.stop_sequence))
    });
    for row in stops {
        let schedule = schedules
            .get_mut(&row.train_code)
            .with_context(|| format!("停站引用了不存在的车次 {}", row.train_code))?;
        schedule.stops.push(SnapshotStop {
            station_name: row.station_name.clone(),
            station_code: row.station_code.clone(),
            arrival_min: row.arrival_minutes as i32,
            departure_min: row.departure_minutes as i32,
        });
    }
    Ok(schedules.into_values().collect())
}

fn valid_telecode(value: &str) -> bool {
    value.len() == 3 && value.chars().all(|ch| ch.is_ascii_uppercase())
}

fn ensure_empty(conn: &Connection) -> Result<()> {
    let mut statement = conn.prepare(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
    )?;
    let names: Vec<String> = statement
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for name in names {
        let escaped = name.replace('"', "\"\"");
        let count: i64 =
            conn.query_row(&format!("SELECT count(*) FROM \"{escaped}\""), [], |row| {
                row.get(0)
            })?;
        if count > 0 {
            bail!("目标数据库非空：表 {name} 已有 {count} 行");
        }
    }
    Ok(())
}

fn insert_station_identity(conn: &Connection, rows: &[StationIdentityRow]) -> Result<()> {
    let mut statement = conn.prepare(
        "INSERT INTO station_identity
           (station_name, telecode, source, updated_at, source_priority)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for row in rows {
        statement.execute(params![
            row.station_name,
            row.telecode,
            row.source,
            row.updated_at,
            row.source_priority
        ])?;
    }
    Ok(())
}

fn insert_dated_snapshot(conn: &Connection, row: &DatedSnapshotRow, text: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO dated_snapshot
           (service_date, text, train_count, data_version, fetched_at, source,
            revision, content_hash, station_index_revision)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0)",
        params![
            row.service_date,
            text,
            row.train_count,
            row.data_version,
            row.fetched_at,
            row.source,
            row.revision,
            row.content_hash
        ],
    )?;
    Ok(())
}

fn insert_train_schedule(conn: &Connection, rows: &[TrainScheduleRow]) -> Result<()> {
    let mut statement = conn.prepare(
        "INSERT INTO train_schedule
           (service_date, train_code, train_no, cancelled, data_version,
            source, source_priority, revision)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?;
    for row in rows {
        statement.execute(params![
            row.service_date,
            row.train_code,
            row.train_no,
            row.cancelled,
            row.data_version,
            row.source,
            row.source_priority,
            row.revision
        ])?;
    }
    Ok(())
}

fn insert_train_stop(conn: &Connection, rows: &[TrainStopRow]) -> Result<()> {
    let mut statement = conn.prepare(
        "INSERT INTO train_stop
           (service_date, train_code, stop_sequence, station_name, station_code,
            arrival_minutes, departure_minutes)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?;
    for row in rows {
        statement.execute(params![
            row.service_date,
            row.train_code,
            row.stop_sequence,
            row.station_name,
            row.station_code,
            row.arrival_minutes,
            row.departure_minutes
        ])?;
    }
    Ok(())
}

fn insert_train_identity(
    conn: &Connection,
    rows: &[TrainIdentityRow],
    snapshot_revision: i64,
) -> Result<()> {
    let mut statement = conn.prepare(
        "INSERT INTO train_identity
           (train_code, service_date, train_no, snapshot_revision, checked_at,
            source, source_priority)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?;
    for row in rows {
        statement.execute(params![
            row.train_code,
            row.service_date,
            row.train_no,
            snapshot_revision,
            row.checked_at,
            row.source,
            row.source_priority
        ])?;
    }
    Ok(())
}

fn insert_train_override(conn: &Connection, rows: &[TrainOverrideRow]) -> Result<()> {
    let mut statement = conn.prepare(
        "INSERT INTO train_override
           (service_date, train_code, train_no, text, source, source_priority,
            checked_at, revision)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?;
    for row in rows {
        statement.execute(params![
            row.service_date,
            row.train_code,
            row.train_no,
            row.text,
            row.source,
            row.source_priority,
            row.checked_at,
            row.revision
        ])?;
    }
    Ok(())
}

fn insert_derived_provenance(conn: &Connection, rows: &[DerivedProvenanceRow]) -> Result<()> {
    let mut statement = conn.prepare(
        "INSERT INTO derived_provenance
           (kind, key, source, source_priority, checked_at, data_version, detail)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?;
    for row in rows {
        statement.execute(params![
            row.kind,
            row.key,
            row.source,
            row.source_priority,
            row.checked_at,
            row.data_version,
            row.detail
        ])?;
    }
    Ok(())
}
