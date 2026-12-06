//! 人工确认后的候选合并：生成可直接导入的新完整种子。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use train_core::{
    SnapshotSchedule, SnapshotStop, is_valid_train_no, materialize_snapshot_text,
    normalize_train_block, parse_snapshot_schedules, snapshot_content_hash,
};

use super::diff::{
    ConflictSelector, DiffCounts, DiffStatus, DiffTable, SeedScheduleView, analyze,
    load_diff_inputs,
};
use super::export::{replace_output_dir, temp_dir, write_bundle};
use super::import::validate_tables;
use super::jsonl::{
    StationIdentityRow, TrainIdentityRow, TrainOverrideRow, TrainScheduleRow, TrainStopRow,
    encode_rows,
};
use super::load::BundleTables;
use super::{
    BUNDLE_SCHEMA_VERSION, BundleFile, BundleKind, BundleManifest, BundleTable,
    DATED_SNAPSHOT_FILE, STATION_IDENTITY_FILE, TRAIN_IDENTITY_FILE, TRAIN_SCHEDULE_FILE,
    TRAIN_STOP_FILE, bundle_id, sha256_hex,
};
use crate::snapshots::SNAPSHOTS_SCHEMA_VERSION;

/// 合并参数。
#[derive(Debug, Clone)]
pub struct MergeOptions {
    pub out: PathBuf,
    pub force: bool,
    pub accept_conflicts: Vec<ConflictSelector>,
}

/// 合并结果。
#[derive(Debug, Clone)]
pub struct MergeSummary {
    pub out: PathBuf,
    pub manifest: BundleManifest,
    pub counts: DiffCounts,
    pub accepted_conflicts: usize,
    pub changed: bool,
}

/// 按优先级合并候选，并写出新的完整种子目录。
pub async fn merge_bundle(
    seed_dir: &Path,
    candidate_dir: &Path,
    options: MergeOptions,
) -> Result<MergeSummary> {
    let (seed_manifest, seed, candidate_manifest, candidate) =
        load_diff_inputs(seed_dir, candidate_dir).await?;
    let diff = analyze(&seed_manifest, &seed, &candidate_manifest, &candidate);
    if !diff.base_matches {
        bail!(
            "候选基线 {} 与种子 {} 不一致；请基于当前种子重新导出候选",
            candidate_manifest
                .base_bundle_id
                .as_deref()
                .unwrap_or("缺失"),
            seed_manifest.bundle_id
        );
    }
    let accepted = accepted_conflicts(&diff.entries, &options.accept_conflicts)?;
    precheck(&diff.entries, &accepted)?;

    let statuses: HashMap<(DiffTable, String), DiffStatus> = diff
        .entries
        .iter()
        .map(|entry| ((entry.table, entry.key.clone()), entry.status))
        .collect();
    let mut changed = false;

    let mut stations: BTreeMap<String, StationIdentityRow> = seed
        .station_identity
        .iter()
        .map(|row| (row.station_name.clone(), row.clone()))
        .collect();
    for row in &candidate.station_identity {
        let key = row.station_name.clone();
        let Some(status) = statuses.get(&(DiffTable::StationIdentity, key.clone())) else {
            continue;
        };
        match status {
            DiffStatus::Add | DiffStatus::Update => {
                stations.insert(key, row.clone());
                changed = true;
            }
            DiffStatus::Conflict
                if conflict_accepted(
                    &accepted,
                    &diff.entries,
                    DiffTable::StationIdentity,
                    &key,
                ) =>
            {
                stations.insert(key, row.clone());
                changed = true;
            }
            DiffStatus::Same => {
                if let Some(existing) = stations.get_mut(&key)
                    && row.updated_at > existing.updated_at
                {
                    existing.updated_at = row.updated_at;
                    changed = true;
                }
            }
            _ => {}
        }
    }

    let mut schedules: BTreeMap<String, TrainScheduleRow> = seed
        .train_schedule
        .iter()
        .map(|row| (row.train_code.clone(), row.clone()))
        .collect();
    let mut stops: BTreeMap<String, Vec<TrainStopRow>> = BTreeMap::new();
    for stop in &seed.train_stop {
        stops
            .entry(stop.train_code.clone())
            .or_default()
            .push(stop.clone());
    }
    for rows in stops.values_mut() {
        rows.sort_by_key(|row| row.stop_sequence);
    }
    let mut identities: BTreeMap<(String, String), TrainIdentityRow> = seed
        .train_identity
        .iter()
        .map(|row| {
            (
                (row.train_code.clone(), row.service_date.clone()),
                row.clone(),
            )
        })
        .collect();
    for row in &candidate.train_identity {
        let key = (row.train_code.clone(), row.service_date.clone());
        let status_key = format!("{}:{}", row.service_date, row.train_code);
        let Some(status) = statuses.get(&(DiffTable::TrainIdentity, status_key)) else {
            continue;
        };
        match status {
            DiffStatus::Add | DiffStatus::Update => {
                identities.insert(key.clone(), row.clone());
                changed = true;
                if let Some(schedule) = schedules.get_mut(&row.train_code)
                    && schedule.train_no != row.train_no
                {
                    schedule.train_no = row.train_no.clone();
                    schedule.source = row.source.clone();
                    schedule.source_priority = row.source_priority;
                    schedule.revision += 1;
                    changed = true;
                }
            }
            DiffStatus::Conflict
                if conflict_accepted(
                    &accepted,
                    &diff.entries,
                    DiffTable::TrainIdentity,
                    &format!("{}:{}", row.service_date, row.train_code),
                ) =>
            {
                identities.insert(key.clone(), row.clone());
                changed = true;
                if let Some(schedule) = schedules.get_mut(&row.train_code) {
                    schedule.train_no = row.train_no.clone();
                    schedule.source = row.source.clone();
                    schedule.source_priority = row.source_priority;
                    schedule.revision += 1;
                }
            }
            DiffStatus::Same => {
                if let Some(existing) = identities.get_mut(&key)
                    && row.checked_at > existing.checked_at
                {
                    existing.checked_at = row.checked_at;
                    changed = true;
                }
            }
            _ => {}
        }
    }

    let station_codes: HashMap<String, String> = stations
        .iter()
        .map(|(name, row)| (name.clone(), row.telecode.clone()))
        .collect();
    let mut views = views_from_rows(&schedules, &stops);
    for row in &candidate.train_override {
        let status_key = format!("{}:{}", row.service_date, row.train_code);
        let Some(status) = statuses.get(&(DiffTable::TrainOverride, status_key.clone())) else {
            continue;
        };
        let apply = matches!(status, DiffStatus::Add | DiffStatus::Update)
            || (*status == DiffStatus::Conflict
                && conflict_accepted(
                    &accepted,
                    &diff.entries,
                    DiffTable::TrainOverride,
                    &status_key,
                ));
        if !apply {
            continue;
        }
        let parsed = parse_override(row, &station_codes)?;
        let existing = views.get(&row.train_code);
        let train_no = effective_train_no(&parsed, row, existing);
        if !is_valid_train_no(&train_no) && !row.train_no.trim().is_empty() {
            bail!("车次 {} 的 train_no 不合法：{train_no}", row.train_code);
        }
        let revision = existing.map_or(1, |view| view.revision + 1);
        let cancelled = if parsed.cancelled { 1 } else { 0 };
        let schedule = TrainScheduleRow {
            service_date: seed_manifest.service_date.clone(),
            train_code: row.train_code.clone(),
            train_no: train_no.clone(),
            cancelled,
            data_version: seed_manifest.data_version.clone(),
            source: row.source.clone(),
            source_priority: row.source_priority,
            revision,
        };
        let merged_stops = parsed
            .stops
            .iter()
            .enumerate()
            .map(|(index, stop)| TrainStopRow {
                service_date: seed_manifest.service_date.clone(),
                train_code: row.train_code.clone(),
                stop_sequence: index as i64,
                station_name: stop.station_name.clone(),
                station_code: stop.station_code.clone(),
                arrival_minutes: i64::from(stop.arrival_min),
                departure_minutes: i64::from(stop.departure_min),
            })
            .collect::<Vec<_>>();
        schedules.insert(row.train_code.clone(), schedule);
        stops.insert(row.train_code.clone(), merged_stops);
        views.insert(
            row.train_code.clone(),
            SeedScheduleView {
                train_no,
                cancelled: parsed.cancelled,
                source_priority: row.source_priority,
                revision,
                stops: stops.get(&row.train_code).cloned().unwrap_or_default(),
            },
        );
        changed = true;
    }

    let schedule_values: Vec<SnapshotSchedule> =
        materialized_schedules(&schedules, &stops, &seed_manifest.service_date)?;
    let text = materialize_snapshot_text(
        &seed_manifest.service_date,
        &seed_manifest.data_version,
        &schedule_values,
    );
    let mut dated = seed
        .dated_snapshot
        .first()
        .context("种子缺少 dated_snapshot")?
        .clone();
    if seed.dated_snapshot.len() != 1 {
        bail!(
            "完整种子必须且只能包含一个 dated_snapshot，实际 {}",
            seed.dated_snapshot.len()
        );
    }
    dated.train_count = schedules.len() as i64;
    dated.content_hash = snapshot_content_hash(&text);
    if changed {
        dated.revision += 1;
    }

    let station_rows: Vec<StationIdentityRow> = stations.into_values().collect();
    let schedule_rows: Vec<TrainScheduleRow> = schedules.into_values().collect();
    let stop_rows: Vec<TrainStopRow> = stops
        .into_values()
        .flat_map(|rows| {
            let mut rows = rows;
            rows.sort_by_key(|row| row.stop_sequence);
            rows
        })
        .collect();
    let identity_rows: Vec<TrainIdentityRow> = identities.into_values().collect();
    let dated_rows = vec![dated];
    let tables = BundleTables {
        station_identity: station_rows,
        dated_snapshot: dated_rows,
        train_schedule: schedule_rows,
        train_stop: stop_rows,
        train_identity: identity_rows,
        train_override: Vec::new(),
        derived_provenance: Vec::new(),
    };
    let files = bundle_files(&tables)?;
    let manifest = BundleManifest {
        bundle_schema_version: BUNDLE_SCHEMA_VERSION,
        state_schema_version: SNAPSHOTS_SCHEMA_VERSION,
        kind: BundleKind::Seed,
        bundle_id: String::new(),
        base_bundle_id: None,
        generated_at: jiff::Timestamp::now().to_string(),
        data_version: seed_manifest.data_version.clone(),
        service_date: seed_manifest.service_date.clone(),
        tables: files
            .iter()
            .map(|(name, file, bytes, rows)| BundleTable {
                name: (*name).to_string(),
                file: (*file).to_string(),
                rows: *rows as u64,
                size: bytes.len() as u64,
                sha256: sha256_hex(bytes),
            })
            .collect(),
    };
    let mut manifest = manifest;
    manifest.bundle_id = bundle_id(&manifest.tables);
    validate_tables(&tables, &manifest)?;

    let temp = temp_dir(&options.out);
    if tokio::fs::try_exists(&temp).await? {
        tokio::fs::remove_dir_all(&temp).await?;
    }
    tokio::fs::create_dir_all(&temp).await?;
    if let Err(error) = write_bundle(&temp, &manifest, &files).await {
        let _ = tokio::fs::remove_dir_all(&temp).await;
        return Err(error);
    }
    replace_output_dir(&temp, &options.out, options.force).await?;
    Ok(MergeSummary {
        out: options.out,
        manifest,
        counts: diff.counts,
        accepted_conflicts: accepted.len(),
        changed,
    })
}

fn accepted_conflicts(
    entries: &[super::diff::DiffEntry],
    selectors: &[ConflictSelector],
) -> Result<HashSet<ConflictSelector>> {
    let conflicts: Vec<&super::diff::DiffEntry> = entries
        .iter()
        .filter(|entry| entry.status == DiffStatus::Conflict)
        .collect();
    let mut accepted = HashSet::new();
    for selector in selectors {
        if !conflicts.iter().any(|entry| selector.matches(entry)) {
            bail!("--accept-conflict 没有匹配到冲突");
        }
        accepted.insert(selector.clone());
    }
    Ok(accepted)
}

fn precheck(
    entries: &[super::diff::DiffEntry],
    accepted: &HashSet<ConflictSelector>,
) -> Result<()> {
    let invalid: Vec<&super::diff::DiffEntry> = entries
        .iter()
        .filter(|entry| entry.status == DiffStatus::Invalid)
        .collect();
    if !invalid.is_empty() {
        bail!("候选含非法记录：{}", describe(&invalid));
    }
    let stale: Vec<&super::diff::DiffEntry> = entries
        .iter()
        .filter(|entry| entry.status == DiffStatus::Stale)
        .collect();
    if !stale.is_empty() {
        bail!("候选含过期记录：{}", describe(&stale));
    }
    let unaccepted: Vec<&super::diff::DiffEntry> = entries
        .iter()
        .filter(|entry| {
            entry.status == DiffStatus::Conflict
                && !accepted.iter().any(|selector| selector.matches(entry))
        })
        .collect();
    if !unaccepted.is_empty() {
        bail!(
            "候选含未确认冲突：{}；审核后逐条加 --accept-conflict <表>:<主键>",
            describe(&unaccepted)
        );
    }
    Ok(())
}

fn describe(entries: &[&super::diff::DiffEntry]) -> String {
    entries
        .iter()
        .take(5)
        .map(|entry| format!("{}:{}（{}）", entry.table.as_str(), entry.key, entry.reason))
        .collect::<Vec<_>>()
        .join("；")
}

fn conflict_accepted(
    accepted: &HashSet<ConflictSelector>,
    entries: &[super::diff::DiffEntry],
    table: DiffTable,
    key: &str,
) -> bool {
    entries.iter().any(|entry| {
        entry.table == table
            && entry.key == key
            && entry.status == DiffStatus::Conflict
            && accepted.iter().any(|selector| selector.matches(entry))
    })
}

fn views_from_rows(
    schedules: &BTreeMap<String, TrainScheduleRow>,
    stops: &BTreeMap<String, Vec<TrainStopRow>>,
) -> BTreeMap<String, SeedScheduleView> {
    schedules
        .iter()
        .map(|(code, row)| {
            (
                code.clone(),
                SeedScheduleView {
                    train_no: row.train_no.clone(),
                    cancelled: row.cancelled != 0,
                    source_priority: row.source_priority,
                    revision: row.revision,
                    stops: stops.get(code).cloned().unwrap_or_default(),
                },
            )
        })
        .collect()
}

fn parse_override(
    row: &TrainOverrideRow,
    station_codes: &HashMap<String, String>,
) -> Result<SnapshotSchedule> {
    let text = normalize_train_block(&row.text);
    let mut parsed = parse_snapshot_schedules(&row.service_date, &text, station_codes);
    if parsed.len() != 1 {
        bail!("车次 {} 的覆盖正文不是单趟", row.train_code);
    }
    let schedule = parsed.remove(0);
    if schedule.stops.len() < 2 {
        bail!("车次 {} 的覆盖正文少于两个停站", row.train_code);
    }
    Ok(schedule)
}

fn effective_train_no(
    parsed: &SnapshotSchedule,
    row: &TrainOverrideRow,
    seed: Option<&SeedScheduleView>,
) -> String {
    if !parsed.train_no.trim().is_empty() {
        parsed.train_no.trim().to_string()
    } else if !row.train_no.trim().is_empty() {
        row.train_no.trim().to_string()
    } else {
        seed.map_or_else(String::new, |view| view.train_no.trim().to_string())
    }
}

fn materialized_schedules(
    schedules: &BTreeMap<String, TrainScheduleRow>,
    stops: &BTreeMap<String, Vec<TrainStopRow>>,
    service_date: &str,
) -> Result<Vec<SnapshotSchedule>> {
    let mut result = Vec::with_capacity(schedules.len());
    for (code, row) in schedules {
        let rows = stops
            .get(code)
            .with_context(|| format!("车次 {code} 没有停站"))?;
        if rows.len() < 2 {
            bail!("车次 {code} 少于两个停站");
        }
        result.push(SnapshotSchedule {
            service_date: service_date.to_string(),
            train_code: row.train_code.clone(),
            train_no: row.train_no.clone(),
            cancelled: row.cancelled != 0,
            stops: rows
                .iter()
                .map(|stop| SnapshotStop {
                    station_name: stop.station_name.clone(),
                    station_code: stop.station_code.clone(),
                    arrival_min: stop.arrival_minutes as i32,
                    departure_min: stop.departure_minutes as i32,
                })
                .collect(),
        });
    }
    Ok(result)
}

fn bundle_files(tables: &BundleTables) -> Result<Vec<BundleFile>> {
    let station_bytes = encode_rows(&tables.station_identity)?;
    let dated_bytes = encode_rows(&tables.dated_snapshot)?;
    let schedule_bytes = encode_rows(&tables.train_schedule)?;
    let stop_bytes = encode_rows(&tables.train_stop)?;
    let identity_bytes = encode_rows(&tables.train_identity)?;
    Ok(vec![
        (
            "station_identity",
            STATION_IDENTITY_FILE,
            station_bytes,
            tables.station_identity.len(),
        ),
        (
            "dated_snapshot",
            DATED_SNAPSHOT_FILE,
            dated_bytes,
            tables.dated_snapshot.len(),
        ),
        (
            "train_schedule",
            TRAIN_SCHEDULE_FILE,
            schedule_bytes,
            tables.train_schedule.len(),
        ),
        (
            "train_stop",
            TRAIN_STOP_FILE,
            stop_bytes,
            tables.train_stop.len(),
        ),
        (
            "train_identity",
            TRAIN_IDENTITY_FILE,
            identity_bytes,
            tables.train_identity.len(),
        ),
    ])
}
