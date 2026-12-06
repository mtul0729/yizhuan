//! 读取并校验状态种子包。

use std::collections::HashSet;
use std::path::{Component, Path};

use anyhow::{Context, Result, bail};
use train_core::is_iso_date;

use super::jsonl::{
    DatedSnapshotRow, DerivedProvenanceRow, StationIdentityRow, TrainIdentityRow, TrainOverrideRow,
    TrainScheduleRow, TrainStopRow, decode_rows,
};
use super::{
    BUNDLE_SCHEMA_VERSION, BundleKind, BundleManifest, MANIFEST_FILE, SEED_TABLES, bundle_id,
    sha256_hex, table_file, validate_bundle_id,
};
use crate::snapshots::SNAPSHOTS_SCHEMA_VERSION;

/// 一个状态包中所有已解析的表。
#[derive(Default)]
pub(crate) struct BundleTables {
    pub(crate) station_identity: Vec<StationIdentityRow>,
    pub(crate) dated_snapshot: Vec<DatedSnapshotRow>,
    pub(crate) train_schedule: Vec<TrainScheduleRow>,
    pub(crate) train_stop: Vec<TrainStopRow>,
    pub(crate) train_identity: Vec<TrainIdentityRow>,
    pub(crate) train_override: Vec<TrainOverrideRow>,
    pub(crate) derived_provenance: Vec<DerivedProvenanceRow>,
}

/// 读取 manifest，校验布局、哈希和类型约束，再加载所有表文件。
pub(crate) async fn load_bundle(bundle_dir: &Path) -> Result<(BundleManifest, BundleTables)> {
    let manifest = load_manifest(bundle_dir).await?;
    validate_manifest(&manifest)?;
    let tables = load_tables(bundle_dir, &manifest).await?;
    Ok((manifest, tables))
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

    match manifest.kind {
        BundleKind::Seed => {
            for required in SEED_TABLES {
                if !names.contains(required) {
                    bail!("种子缺少必需表 {required}");
                }
            }
            if manifest.base_bundle_id.is_some() {
                bail!("完整种子不能设置 baseBundleId");
            }
        }
        BundleKind::Candidate => {
            if manifest.base_bundle_id.is_none() {
                bail!("候选批次缺少 baseBundleId");
            }
            for required in ["station_identity", "train_identity"] {
                if !names.contains(required) {
                    bail!("候选批次缺少必需表 {required}");
                }
            }
            for forbidden in ["dated_snapshot", "train_schedule", "train_stop"] {
                if names.contains(forbidden) {
                    bail!("候选批次不能包含 {forbidden}");
                }
            }
            if names.contains("derived_provenance") {
                bail!("候选批次不能包含 derived_provenance");
            }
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
    Ok(tables)
}
