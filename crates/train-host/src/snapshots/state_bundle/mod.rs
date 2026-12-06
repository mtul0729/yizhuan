//! 状态种子包：`manifest.json` 加每表一个 JSONL 文件。
//!
//! 规范模型是 `snapshots.db` 的 schema；这里只做可移植投影。导出与导入默认
//! 离线，不读取查询历史、Cookie 或账号凭证。

mod diff;
mod export;
mod import;
mod jsonl;
mod load;
mod manifest;
mod merge;
mod package;

pub use diff::{
    ConflictSelector, DiffCounts, DiffEntry, DiffStatus, DiffSummary, DiffTable, diff_bundle,
};
pub use export::{ExportOptions, ExportSummary, export_bundle};
pub use import::{ImportSummary, import_bundle};
pub use manifest::{BUNDLE_SCHEMA_VERSION, BundleKind, BundleManifest, BundleTable};
pub use merge::{MergeOptions, MergeSummary, merge_bundle};
pub use package::{ImportOptions, PackageImportSummary, import_package};

use anyhow::{Result, bail};
use sha2::{Digest, Sha256};

pub(super) type BundleFile = (&'static str, &'static str, Vec<u8>, usize);

use super::SNAPSHOTS_SCHEMA_VERSION;

pub(crate) const STATION_IDENTITY_FILE: &str = "station_identity.jsonl";
pub(crate) const DATED_SNAPSHOT_FILE: &str = "dated_snapshot.jsonl";
pub(crate) const TRAIN_SCHEDULE_FILE: &str = "train_schedule.jsonl";
pub(crate) const TRAIN_STOP_FILE: &str = "train_stop.jsonl";
pub(crate) const TRAIN_IDENTITY_FILE: &str = "train_identity.jsonl";
pub(crate) const TRAIN_OVERRIDE_FILE: &str = "train_override.jsonl";
pub(crate) const DERIVED_PROVENANCE_FILE: &str = "derived_provenance.jsonl";
pub(crate) const MANIFEST_FILE: &str = "manifest.json";

pub(crate) const SEED_TABLES: [&str; 5] = [
    "station_identity",
    "dated_snapshot",
    "train_schedule",
    "train_stop",
    "train_identity",
];

pub(crate) const CANDIDATE_TABLES: [&str; 3] =
    ["station_identity", "train_identity", "train_override"];

pub(crate) fn table_file(name: &str) -> Option<&'static str> {
    match name {
        "station_identity" => Some(STATION_IDENTITY_FILE),
        "dated_snapshot" => Some(DATED_SNAPSHOT_FILE),
        "train_schedule" => Some(TRAIN_SCHEDULE_FILE),
        "train_stop" => Some(TRAIN_STOP_FILE),
        "train_identity" => Some(TRAIN_IDENTITY_FILE),
        "train_override" => Some(TRAIN_OVERRIDE_FILE),
        "derived_provenance" => Some(DERIVED_PROVENANCE_FILE),
        _ => None,
    }
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// `bundleId` 只覆盖布局版本、schema 版本和按表名排序后的文件哈希。
pub(crate) fn bundle_id(tables: &[BundleTable]) -> String {
    let mut sorted = tables.to_vec();
    sorted.sort_by(|left, right| left.name.cmp(&right.name));
    let mut hasher = Sha256::new();
    hasher.update(BUNDLE_SCHEMA_VERSION.to_string().as_bytes());
    hasher.update(b"\0");
    hasher.update(SNAPSHOTS_SCHEMA_VERSION.to_string().as_bytes());
    hasher.update(b"\0");
    for table in sorted {
        hasher.update(table.name.as_bytes());
        hasher.update(b"\0");
        hasher.update(table.sha256.as_bytes());
        hasher.update(b"\0");
    }
    format!("sha256:{}", hex::encode(hasher.finalize()))
}

pub(crate) fn validate_bundle_id(value: &str) -> Result<()> {
    let Some(hex_part) = value.strip_prefix("sha256:") else {
        bail!("bundleId 需要 sha256: 前缀");
    };
    if hex_part.len() != 64 || !hex_part.chars().all(|ch| ch.is_ascii_hexdigit()) {
        bail!("bundleId 需要 64 位十六进制摘要");
    }
    Ok(())
}
