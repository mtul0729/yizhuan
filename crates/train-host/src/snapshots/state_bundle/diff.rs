//! 候选批次与完整种子的只读差异报告。
//!
//! diff 不信任导出器的过滤结论：所有候选行都在这里重新校验来源、主键、
//! 业务值和优先级，再决定 add / update / same / conflict / stale / invalid。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::str::FromStr;

use anyhow::{Result, bail};
use serde::Serialize;
use train_core::{
    SnapshotSchedule, identity_source_priority, is_iso_date, is_telecode, is_valid_train_no,
    normalize_train_block, parse_snapshot_schedules,
};

use super::jsonl::{StationIdentityRow, TrainIdentityRow, TrainOverrideRow, TrainStopRow};
use super::load::{BundleTables, load_bundle};
use super::{BundleKind, BundleManifest};

/// diff 涉及的状态表。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffTable {
    StationIdentity,
    TrainIdentity,
    TrainOverride,
}

impl DiffTable {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::StationIdentity => "station_identity",
            Self::TrainIdentity => "train_identity",
            Self::TrainOverride => "train_override",
        }
    }

    fn from_name(value: &str) -> Option<Self> {
        match value {
            "station_identity" => Some(Self::StationIdentity),
            "train_identity" => Some(Self::TrainIdentity),
            "train_override" => Some(Self::TrainOverride),
            _ => None,
        }
    }
}

/// 单行差异类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffStatus {
    Add,
    Update,
    Same,
    Conflict,
    Stale,
    Invalid,
    Ignored,
}

impl DiffStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::Update => "update",
            Self::Same => "same",
            Self::Conflict => "conflict",
            Self::Stale => "stale",
            Self::Invalid => "invalid",
            Self::Ignored => "ignored",
        }
    }

    fn bump(self, counts: &mut DiffCounts) {
        match self {
            Self::Add => counts.add += 1,
            Self::Update => counts.update += 1,
            Self::Same => counts.same += 1,
            Self::Conflict => counts.conflict += 1,
            Self::Stale => counts.stale += 1,
            Self::Invalid => counts.invalid += 1,
            Self::Ignored => counts.ignored += 1,
        }
    }
}

/// 按类别汇总的计数。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct DiffCounts {
    pub add: u64,
    pub update: u64,
    pub same: u64,
    pub conflict: u64,
    pub stale: u64,
    pub invalid: u64,
    pub ignored: u64,
}

/// 一条可定位的差异。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiffEntry {
    pub table: DiffTable,
    pub key: String,
    pub status: DiffStatus,
    pub reason: String,
}

/// 一次 dry-run 的完整报告。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffSummary {
    pub seed_bundle_id: String,
    pub candidate_bundle_id: String,
    pub base_matches: bool,
    pub service_date: String,
    pub counts: DiffCounts,
    pub entries: Vec<DiffEntry>,
}

/// 人工接受某个冲突时使用的主键选择器。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ConflictSelector {
    table: DiffTable,
    key: String,
}

impl ConflictSelector {
    pub fn matches(&self, entry: &DiffEntry) -> bool {
        self.table == entry.table && self.key == entry.key
    }
}

impl FromStr for ConflictSelector {
    type Err = String;

    fn from_str(value: &str) -> std::result::Result<Self, Self::Err> {
        let Some((table_name, key)) = value.split_once(':') else {
            return Err("冲突选择器需要写成 <表>:<主键>".to_string());
        };
        let table = DiffTable::from_name(table_name)
            .ok_or_else(|| format!("未知的冲突表：{table_name}"))?;
        if key.is_empty() {
            return Err("冲突选择器缺少主键".to_string());
        }
        match table {
            DiffTable::StationIdentity => {}
            DiffTable::TrainIdentity | DiffTable::TrainOverride => {
                let Some((date, code)) = key.split_once(':') else {
                    return Err("车次选择器需要写成 <表>:<服务日>:<车次>".to_string());
                };
                if !is_iso_date(date) {
                    return Err(format!("服务日需要 YYYY-MM-DD，收到 {date}"));
                }
                if code.is_empty() || code.contains(':') {
                    return Err("车次选择器缺少合法车次".to_string());
                }
            }
        }
        Ok(Self {
            table,
            key: key.to_string(),
        })
    }
}

/// 种子中一趟车的比较视图。
#[derive(Debug, Clone)]
pub(super) struct SeedScheduleView {
    pub train_no: String,
    pub cancelled: bool,
    pub source_priority: i64,
    pub revision: i64,
    pub stops: Vec<TrainStopRow>,
}

pub(super) async fn load_diff_inputs(
    seed_dir: &Path,
    candidate_dir: &Path,
) -> Result<(BundleManifest, BundleTables, BundleManifest, BundleTables)> {
    let (seed_manifest, seed) = load_bundle(seed_dir).await?;
    let (candidate_manifest, candidate) = load_bundle(candidate_dir).await?;
    if seed_manifest.kind != BundleKind::Seed {
        bail!(
            "--seed 必须指向完整种子，不能是 {}",
            seed_manifest.kind.as_str()
        );
    }
    if candidate_manifest.kind != BundleKind::Candidate {
        bail!(
            "--candidate 必须指向候选批次，不能是 {}",
            candidate_manifest.kind.as_str()
        );
    }
    if seed_manifest.service_date != candidate_manifest.service_date {
        bail!(
            "种子服务日 {} 与候选服务日 {} 不一致",
            seed_manifest.service_date,
            candidate_manifest.service_date
        );
    }
    Ok((seed_manifest, seed, candidate_manifest, candidate))
}

/// 读取种子与候选，生成只读差异报告。
pub async fn diff_bundle(seed_dir: &Path, candidate_dir: &Path) -> Result<DiffSummary> {
    let (seed_manifest, seed, candidate_manifest, candidate) =
        load_diff_inputs(seed_dir, candidate_dir).await?;
    Ok(analyze(
        &seed_manifest,
        &seed,
        &candidate_manifest,
        &candidate,
    ))
}

pub(super) fn analyze(
    seed_manifest: &BundleManifest,
    seed: &BundleTables,
    candidate_manifest: &BundleManifest,
    candidate: &BundleTables,
) -> DiffSummary {
    let mut entries = Vec::new();
    let mut counts = DiffCounts::default();
    let base_matches =
        candidate_manifest.base_bundle_id.as_deref() == Some(seed_manifest.bundle_id.as_str());
    if !base_matches {
        push(
            &mut entries,
            &mut counts,
            DiffTable::StationIdentity,
            "manifest:baseBundleId".to_string(),
            DiffStatus::Stale,
            format!(
                "候选基线 {} 与当前种子 {} 不一致",
                candidate_manifest
                    .base_bundle_id
                    .as_deref()
                    .unwrap_or("缺失"),
                seed_manifest.bundle_id
            ),
        );
    }

    let station_codes = station_codes(seed, candidate);
    diff_stations(seed, candidate, &mut entries, &mut counts);
    diff_train_identities(
        seed_manifest,
        candidate_manifest,
        seed,
        candidate,
        &mut entries,
        &mut counts,
    );
    diff_overrides(
        candidate_manifest,
        seed,
        candidate,
        &station_codes,
        &mut entries,
        &mut counts,
    );

    DiffSummary {
        seed_bundle_id: seed_manifest.bundle_id.clone(),
        candidate_bundle_id: candidate_manifest.bundle_id.clone(),
        base_matches,
        service_date: seed_manifest.service_date.clone(),
        counts,
        entries,
    }
}

fn diff_stations(
    seed: &BundleTables,
    candidate: &BundleTables,
    entries: &mut Vec<DiffEntry>,
    counts: &mut DiffCounts,
) {
    let seed_rows: HashMap<&str, &StationIdentityRow> = seed
        .station_identity
        .iter()
        .map(|row| (row.station_name.as_str(), row))
        .collect();
    let duplicates = duplicate_keys(
        candidate
            .station_identity
            .iter()
            .map(|row| row.station_name.clone()),
    );
    for key in &duplicates {
        push(
            entries,
            counts,
            DiffTable::StationIdentity,
            key.clone(),
            DiffStatus::Invalid,
            "候选批次含重复主键".to_string(),
        );
    }

    let mut mentioned = HashSet::new();
    for row in &candidate.station_identity {
        let key = row.station_name.clone();
        mentioned.insert(key.clone());
        if duplicates.contains(&key) {
            continue;
        }
        if let Err(reason) = validate_station(row) {
            push(
                entries,
                counts,
                DiffTable::StationIdentity,
                key,
                DiffStatus::Invalid,
                reason,
            );
            continue;
        }
        let Some(seed_row) = seed_rows.get(row.station_name.as_str()) else {
            push(
                entries,
                counts,
                DiffTable::StationIdentity,
                key,
                DiffStatus::Add,
                "种子没有该站".to_string(),
            );
            continue;
        };
        let status = if row.telecode == seed_row.telecode {
            DiffStatus::Same
        } else if row.source_priority > seed_row.source_priority {
            DiffStatus::Update
        } else if row.source_priority == seed_row.source_priority {
            DiffStatus::Conflict
        } else {
            DiffStatus::Stale
        };
        let reason = match status {
            DiffStatus::Same => "电报码相同".to_string(),
            DiffStatus::Update => format!(
                "{} -> {}，来源优先级 {} > {}",
                seed_row.telecode, row.telecode, row.source_priority, seed_row.source_priority
            ),
            DiffStatus::Conflict => format!(
                "同优先级 {} 下电报码不同：{} vs {}",
                row.source_priority, seed_row.telecode, row.telecode
            ),
            DiffStatus::Stale => format!(
                "来源优先级 {} 低于种子的 {}",
                row.source_priority, seed_row.source_priority
            ),
            _ => unreachable!(),
        };
        push(
            entries,
            counts,
            DiffTable::StationIdentity,
            key,
            status,
            reason,
        );
    }
    counts.ignored += seed
        .station_identity
        .iter()
        .filter(|row| !mentioned.contains(&row.station_name))
        .count() as u64;
}

fn diff_train_identities(
    seed_manifest: &BundleManifest,
    candidate_manifest: &BundleManifest,
    seed: &BundleTables,
    candidate: &BundleTables,
    entries: &mut Vec<DiffEntry>,
    counts: &mut DiffCounts,
) {
    let seed_rows: HashMap<(&str, &str), &TrainIdentityRow> = seed
        .train_identity
        .iter()
        .map(|row| ((row.train_code.as_str(), row.service_date.as_str()), row))
        .collect();
    let duplicates = duplicate_keys(candidate.train_identity.iter().map(train_identity_key));
    for key in &duplicates {
        push(
            entries,
            counts,
            DiffTable::TrainIdentity,
            key.clone(),
            DiffStatus::Invalid,
            "候选批次含重复主键".to_string(),
        );
    }

    let mut mentioned = HashSet::new();
    for row in &candidate.train_identity {
        let key = train_identity_key(row);
        mentioned.insert(key.clone());
        if duplicates.contains(&key) {
            continue;
        }
        if let Err(reason) = validate_train_identity(row, &candidate_manifest.service_date) {
            push(
                entries,
                counts,
                DiffTable::TrainIdentity,
                key,
                DiffStatus::Invalid,
                reason,
            );
            continue;
        }
        let Some(seed_row) = seed_rows.get(&(row.train_code.as_str(), row.service_date.as_str()))
        else {
            push(
                entries,
                counts,
                DiffTable::TrainIdentity,
                key,
                DiffStatus::Add,
                "种子没有该车次身份".to_string(),
            );
            continue;
        };
        let status = if row.train_no == seed_row.train_no {
            DiffStatus::Same
        } else if row.source == seed_row.source && row.checked_at < seed_row.checked_at {
            DiffStatus::Stale
        } else if row.source_priority > seed_row.source_priority {
            DiffStatus::Update
        } else if row.source_priority == seed_row.source_priority {
            DiffStatus::Conflict
        } else {
            DiffStatus::Stale
        };
        let reason = match status {
            DiffStatus::Same => "train_no 相同".to_string(),
            DiffStatus::Update => format!(
                "{} -> {}，来源优先级 {} > {}",
                seed_row.train_no, row.train_no, row.source_priority, seed_row.source_priority
            ),
            DiffStatus::Conflict => format!(
                "同优先级 {} 下 train_no 不同：{} vs {}",
                row.source_priority, seed_row.train_no, row.train_no
            ),
            DiffStatus::Stale => format!(
                "候选核验时间 {} 早于种子 {} 或优先级不足",
                row.checked_at, seed_row.checked_at
            ),
            _ => unreachable!(),
        };
        push(
            entries,
            counts,
            DiffTable::TrainIdentity,
            key,
            status,
            reason,
        );
    }
    counts.ignored += seed
        .train_identity
        .iter()
        .filter(|row| {
            row.service_date == seed_manifest.service_date
                && !mentioned.contains(&train_identity_key(row))
        })
        .count() as u64;
}

fn diff_overrides(
    candidate_manifest: &BundleManifest,
    seed: &BundleTables,
    candidate: &BundleTables,
    station_codes: &HashMap<String, String>,
    entries: &mut Vec<DiffEntry>,
    counts: &mut DiffCounts,
) {
    let seed_schedules = seed_schedule_views(seed);
    let duplicates = duplicate_keys(candidate.train_override.iter().map(override_key));
    for key in &duplicates {
        push(
            entries,
            counts,
            DiffTable::TrainOverride,
            key.clone(),
            DiffStatus::Invalid,
            "候选批次含重复主键".to_string(),
        );
    }

    for row in &candidate.train_override {
        let key = override_key(row);
        if duplicates.contains(&key) {
            continue;
        }
        let parsed = match validate_override(row, &candidate_manifest.service_date, station_codes) {
            Ok(parsed) => parsed,
            Err(reason) => {
                push(
                    entries,
                    counts,
                    DiffTable::TrainOverride,
                    key,
                    DiffStatus::Invalid,
                    reason,
                );
                continue;
            }
        };
        let Some(seed_schedule) = seed_schedules.get(&row.train_code) else {
            let effective_train_no = effective_train_no(&parsed, row, None);
            if !is_valid_train_no(&effective_train_no) {
                push(
                    entries,
                    counts,
                    DiffTable::TrainOverride,
                    key,
                    DiffStatus::Invalid,
                    "新增车次缺少合法 train_no".to_string(),
                );
                continue;
            }
            push(
                entries,
                counts,
                DiffTable::TrainOverride,
                key,
                DiffStatus::Add,
                "种子没有该车次".to_string(),
            );
            continue;
        };
        let train_no = effective_train_no(&parsed, row, Some(seed_schedule));
        if schedules_equal(seed_schedule, &parsed, &train_no) {
            push(
                entries,
                counts,
                DiffTable::TrainOverride,
                key,
                DiffStatus::Same,
                "正文与种子一致".to_string(),
            );
            continue;
        }
        let status = if row.source_priority > seed_schedule.source_priority {
            DiffStatus::Update
        } else if row.source_priority == seed_schedule.source_priority {
            DiffStatus::Conflict
        } else {
            DiffStatus::Stale
        };
        let reason = match status {
            DiffStatus::Update => format!(
                "来源优先级 {} > {}",
                row.source_priority, seed_schedule.source_priority
            ),
            DiffStatus::Conflict => format!("同优先级 {} 下正文不同", row.source_priority),
            DiffStatus::Stale => format!(
                "来源优先级 {} 低于种子的 {}",
                row.source_priority, seed_schedule.source_priority
            ),
            _ => unreachable!(),
        };
        push(
            entries,
            counts,
            DiffTable::TrainOverride,
            key,
            status,
            reason,
        );
    }
}

fn push(
    entries: &mut Vec<DiffEntry>,
    counts: &mut DiffCounts,
    table: DiffTable,
    key: String,
    status: DiffStatus,
    reason: String,
) {
    status.bump(counts);
    entries.push(DiffEntry {
        table,
        key,
        status,
        reason,
    });
}

fn duplicate_keys(keys: impl Iterator<Item = String>) -> HashSet<String> {
    let mut seen = HashSet::new();
    let mut duplicates = HashSet::new();
    for key in keys {
        if !seen.insert(key.clone()) {
            duplicates.insert(key);
        }
    }
    duplicates
}

fn station_codes(seed: &BundleTables, candidate: &BundleTables) -> HashMap<String, String> {
    let mut codes = HashMap::new();
    for row in &seed.station_identity {
        codes.insert(row.station_name.clone(), row.telecode.clone());
    }
    for row in &candidate.station_identity {
        if validate_station(row).is_ok() {
            codes.insert(row.station_name.clone(), row.telecode.clone());
        }
    }
    codes
}

fn validate_station(row: &StationIdentityRow) -> std::result::Result<(), String> {
    if row.station_name.trim().is_empty() {
        return Err("站名为空".to_string());
    }
    if !is_telecode(&row.telecode) {
        return Err(format!("电报码不合法：{}", row.telecode));
    }
    if row.updated_at <= 0 {
        return Err("updated_at 未提供核验时间".to_string());
    }
    let Some(priority) = canonical_priority(&row.source) else {
        return Err(format!("来源不合法：{}", row.source));
    };
    if row.source == "lulutong" {
        return Err("路路通站点候选缺少交叉核验标记".to_string());
    }
    if row.source_priority != priority {
        return Err(format!(
            "source_priority 与来源不一致：{} vs {priority}",
            row.source_priority
        ));
    }
    Ok(())
}

fn validate_train_identity(
    row: &TrainIdentityRow,
    service_date: &str,
) -> std::result::Result<(), String> {
    if row.train_code.trim().is_empty() {
        return Err("车次为空".to_string());
    }
    if row.service_date != service_date {
        return Err(format!("服务日不是基线日 {service_date}"));
    }
    if !is_valid_train_no(&row.train_no) {
        return Err(format!("train_no 不合法：{}", row.train_no));
    }
    if row.checked_at <= 0 {
        return Err("checked_at 未提供核验时间".to_string());
    }
    let Some(priority) = canonical_priority(&row.source) else {
        return Err(format!("来源不合法：{}", row.source));
    };
    if priority < 100 || row.source_priority != priority {
        return Err(format!(
            "source_priority 与来源不一致：{} vs {priority}",
            row.source_priority
        ));
    }
    Ok(())
}

fn validate_override(
    row: &TrainOverrideRow,
    service_date: &str,
    station_codes: &HashMap<String, String>,
) -> std::result::Result<SnapshotSchedule, String> {
    if row.train_code.trim().is_empty() {
        return Err("车次为空".to_string());
    }
    if row.service_date != service_date {
        return Err(format!("服务日不是基线日 {service_date}"));
    }
    if !row.train_no.trim().is_empty() && !is_valid_train_no(&row.train_no) {
        return Err(format!("train_no 不合法：{}", row.train_no));
    }
    if row.checked_at.trim().is_empty() {
        return Err("checked_at 为空".to_string());
    }
    if row.revision < 1 {
        return Err("revision 必须大于等于 1".to_string());
    }
    let Some(priority) = canonical_priority(&row.source) else {
        return Err(format!("来源不合法：{}", row.source));
    };
    if priority < 100 || row.source_priority != priority {
        return Err(format!(
            "source_priority 与来源不一致：{} vs {priority}",
            row.source_priority
        ));
    }
    let text = normalize_train_block(&row.text);
    if text.is_empty() {
        return Err("正文为空".to_string());
    }
    let mut parsed = parse_snapshot_schedules(service_date, &text, station_codes);
    if parsed.len() != 1 {
        return Err(format!("正文应只包含一趟车，实际 {}", parsed.len()));
    }
    let schedule = parsed.remove(0);
    if schedule.stops.len() < 2 {
        return Err("正文少于两个停站".to_string());
    }
    if !schedule
        .train_code
        .eq_ignore_ascii_case(row.train_code.trim())
    {
        return Err(format!(
            "正文车次 {} 与主键 {} 不一致",
            schedule.train_code, row.train_code
        ));
    }
    Ok(schedule)
}

fn canonical_priority(source: &str) -> Option<i64> {
    if source == "manual" || source == "lulutong" || source.starts_with("12306") {
        Some(identity_source_priority(source, None))
    } else {
        None
    }
}

fn train_identity_key(row: &TrainIdentityRow) -> String {
    format!("{}:{}", row.service_date, row.train_code)
}

fn override_key(row: &TrainOverrideRow) -> String {
    format!("{}:{}", row.service_date, row.train_code)
}

pub(super) fn seed_schedule_views(seed: &BundleTables) -> BTreeMap<String, SeedScheduleView> {
    let mut views: BTreeMap<String, SeedScheduleView> = seed
        .train_schedule
        .iter()
        .map(|row| {
            (
                row.train_code.clone(),
                SeedScheduleView {
                    train_no: row.train_no.clone(),
                    cancelled: row.cancelled != 0,
                    source_priority: row.source_priority,
                    revision: row.revision,
                    stops: Vec::new(),
                },
            )
        })
        .collect();
    for stop in &seed.train_stop {
        if let Some(view) = views.get_mut(&stop.train_code) {
            view.stops.push(stop.clone());
        }
    }
    for view in views.values_mut() {
        view.stops.sort_by_key(|stop| stop.stop_sequence);
    }
    views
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

fn schedules_equal(seed: &SeedScheduleView, parsed: &SnapshotSchedule, train_no: &str) -> bool {
    seed.train_no.trim() == train_no
        && seed.cancelled == parsed.cancelled
        && seed.stops.len() == parsed.stops.len()
        && seed.stops.iter().zip(&parsed.stops).all(|(left, right)| {
            left.station_name == right.station_name
                && left.station_code == right.station_code
                && left.arrival_minutes == i64::from(right.arrival_min)
                && left.departure_minutes == i64::from(right.departure_min)
        })
}
