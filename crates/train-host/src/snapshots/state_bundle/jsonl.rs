//! JSONL 记录结构与严格读写。

use anyhow::{Context, Result, bail};
use serde::Serialize;
use serde::de::DeserializeOwned;

/// `dated_snapshot` 的可移植投影；`text` 是物化缓存，不进入种子。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DatedSnapshotRow {
    pub service_date: String,
    pub train_count: i64,
    pub data_version: String,
    pub fetched_at: String,
    pub source: String,
    pub revision: i64,
    pub content_hash: String,
}

/// `train_schedule` 的一行。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TrainScheduleRow {
    pub service_date: String,
    pub train_code: String,
    pub train_no: String,
    pub cancelled: i64,
    pub data_version: String,
    pub source: String,
    pub source_priority: i64,
    pub revision: i64,
}

/// `train_stop` 的一行。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TrainStopRow {
    pub service_date: String,
    pub train_code: String,
    pub stop_sequence: i64,
    pub station_name: String,
    pub station_code: String,
    pub arrival_minutes: i64,
    pub departure_minutes: i64,
}

/// `station_identity` 的一行。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StationIdentityRow {
    pub station_name: String,
    pub telecode: String,
    pub source: String,
    pub updated_at: i64,
    pub source_priority: i64,
}

/// `train_identity` 的可移植投影；`snapshot_revision` 由目标库重建。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TrainIdentityRow {
    pub train_code: String,
    pub service_date: String,
    pub train_no: String,
    pub checked_at: i64,
    pub source: String,
    pub source_priority: i64,
}

/// `train_override` 的一行；候选批次用它携带审核证据。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TrainOverrideRow {
    pub service_date: String,
    pub train_code: String,
    pub train_no: String,
    pub text: String,
    pub source: String,
    pub source_priority: i64,
    pub checked_at: String,
    pub revision: i64,
}

/// `derived_provenance` 的可移植投影；`run_id` 不导出。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DerivedProvenanceRow {
    pub kind: String,
    pub key: String,
    pub source: String,
    pub source_priority: i64,
    pub checked_at: String,
    pub data_version: String,
    pub detail: String,
}

/// 把记录按声明字段顺序写成一行一个 JSON 对象。
pub(crate) fn encode_rows<T: Serialize>(rows: &[T]) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    for row in rows {
        serde_json::to_writer(&mut bytes, row)?;
        bytes.push(b'\n');
    }
    Ok(bytes)
}

/// 严格读取 JSONL：拒绝 BOM、CRLF、空行、缺字段、额外字段和非法 JSON。
pub(crate) fn decode_rows<T: DeserializeOwned>(bytes: &[u8], table: &str) -> Result<Vec<T>> {
    let text =
        std::str::from_utf8(bytes).with_context(|| format!("{table}.jsonl 不是合法 UTF-8"))?;
    if text.starts_with('\u{feff}') {
        bail!("{table}.jsonl 不允许 BOM");
    }
    let mut lines: Vec<&str> = text.split('\n').collect();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    let mut rows = Vec::with_capacity(lines.len());
    for (index, line) in lines.into_iter().enumerate() {
        let line_number = index + 1;
        if line.is_empty() {
            bail!("{table}.jsonl 第 {line_number} 行为空");
        }
        if line.contains('\r') {
            bail!("{table}.jsonl 第 {line_number} 行必须使用 LF 换行");
        }
        let row = serde_json::from_str(line)
            .with_context(|| format!("{table}.jsonl 第 {line_number} 行不是合法的 {table} 记录"))?;
        rows.push(row);
    }
    Ok(rows)
}
