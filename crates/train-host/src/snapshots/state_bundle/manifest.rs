//! 状态种子包的 manifest。

use serde::{Deserialize, Serialize};

/// 种子包布局版本；与数据库 schema 版本分开演进。
pub const BUNDLE_SCHEMA_VERSION: u32 = 1;

/// 种子包类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BundleKind {
    /// 维护者审核后的完整种子。
    Seed,
    /// 普通实例导出的候选增量。
    Candidate,
}

impl BundleKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Seed => "seed",
            Self::Candidate => "candidate",
        }
    }
}

/// 单个表文件的元数据。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BundleTable {
    pub name: String,
    pub file: String,
    pub rows: u64,
    pub size: u64,
    pub sha256: String,
}

/// `manifest.json` 的完整结构。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BundleManifest {
    pub bundle_schema_version: u32,
    pub state_schema_version: i64,
    pub kind: BundleKind,
    pub bundle_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_bundle_id: Option<String>,
    pub generated_at: String,
    pub data_version: String,
    pub service_date: String,
    pub tables: Vec<BundleTable>,
}
