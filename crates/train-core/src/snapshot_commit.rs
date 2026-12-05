//! 同步写入的暂存语义：更新器先解析、不直接落库，成功后由外壳单事务提交。
//!
//! 核心只负责校验、身份 / 状态来源优先级与暂存内容；SQLite 事务、内容
//! 哈希落库和账本写入由平台外壳完成。

use crate::dated_snapshots::{SnapshotMeta, count_timetable_trains, is_iso_date};

/// 逐车开行状态；数值与 TypeScript `RunStatus` 和 SQLite 列保持一致。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunStatus {
    Unknown = 0,
    Running = 1,
    Stopped = 2,
}

impl RunStatus {
    pub fn as_i64(self) -> i64 {
        self as i64
    }

    pub fn from_i64(value: i64) -> Self {
        match value {
            1 => Self::Running,
            2 => Self::Stopped,
            _ => Self::Unknown,
        }
    }
}

/// 身份来源优先级：人工最高，12306 次之，路路通离线包最低。
pub fn identity_source_priority(source: &str, explicit: Option<i64>) -> i64 {
    if let Some(priority) = explicit {
        return priority;
    }
    if source == "manual" {
        return 400;
    }
    if source.starts_with("12306") {
        return 100;
    }
    if source == "lulutong" {
        return 20;
    }
    0
}

/// 12306 是权威来源，路路通停运只作为低优先级 tombstone。
pub fn service_status_source_priority(source: &str) -> i64 {
    match source {
        "12306" => 100,
        "lulutong" => 20,
        _ => 0,
    }
}

/// 12306 内部车次号；格式不合法时调用方应静默跳过。
pub fn is_valid_train_no(value: &str) -> bool {
    (6..=24).contains(&value.chars().count()) && value.chars().all(|ch| ch.is_ascii_alphanumeric())
}

/// 车次身份暂存记录，字段与 TypeScript `TrainIdentityRecord` 对齐。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrainIdentityRecord {
    pub train_code: String,
    pub service_date: String,
    pub train_no: String,
    pub snapshot_revision: Option<i64>,
    pub checked_at: i64,
    pub source: String,
    pub source_priority: Option<i64>,
}

impl TrainIdentityRecord {
    pub fn new(
        train_code: &str,
        service_date: &str,
        train_no: &str,
        checked_at: i64,
        source: &str,
    ) -> Self {
        Self {
            train_code: train_code.to_string(),
            service_date: service_date.to_string(),
            train_no: train_no.to_string(),
            snapshot_revision: None,
            checked_at,
            source: source.to_string(),
            source_priority: None,
        }
    }
}

/// 逐车开行状态暂存记录，字段与 TypeScript `ServiceStatusRecord` 对齐。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceStatusRecord {
    pub train_code: String,
    pub service_date: String,
    pub status: RunStatus,
    pub checked_at: i64,
    pub source: String,
    pub source_priority: Option<i64>,
    pub snapshot_revision: Option<i64>,
    pub train_no: Option<String>,
    pub attempts: Option<i64>,
    pub last_attempt_at: Option<i64>,
}

impl ServiceStatusRecord {
    pub fn new(
        train_code: &str,
        service_date: &str,
        status: RunStatus,
        checked_at: i64,
        source: &str,
    ) -> Self {
        Self {
            train_code: train_code.to_string(),
            service_date: service_date.to_string(),
            status,
            checked_at,
            source: source.to_string(),
            source_priority: None,
            snapshot_revision: None,
            train_no: None,
            attempts: None,
            last_attempt_at: None,
        }
    }
}

/// 快照写入参数；缺省值与 TypeScript 一致。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SnapshotWriteOptions {
    pub train_count: Option<usize>,
    pub data_version: Option<String>,
    pub fetched_at: Option<String>,
    pub source: Option<String>,
}

/// 已通过校验、等待外壳落库的快照正文。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotDraft {
    pub service_date: String,
    pub text: String,
    pub train_count: usize,
    pub data_version: String,
    pub fetched_at: String,
    pub source: String,
}

/// 暂存中的快照、身份与状态；提交时由外壳一次性取走。
///
/// 服务日必须在构造时确定，正文与状态暂存阶段即校验一致性；身份记录在
/// 落库时再按车次号与日期过滤，避免一条坏记录拖垮整批。
#[derive(Debug, Clone)]
pub struct StagedSnapshotCommit {
    service_date: String,
    text: String,
    train_count: usize,
    write_options: SnapshotWriteOptions,
    statuses: Vec<ServiceStatusRecord>,
    identities: Vec<TrainIdentityRecord>,
}

impl StagedSnapshotCommit {
    pub fn new(service_date: &str) -> Result<Self, String> {
        if !is_iso_date(service_date) {
            return Err(format!("服务日不合法：{service_date}"));
        }
        Ok(Self {
            service_date: service_date.to_string(),
            text: String::new(),
            train_count: 0,
            write_options: SnapshotWriteOptions::default(),
            statuses: Vec::new(),
            identities: Vec::new(),
        })
    }

    pub fn service_date(&self) -> &str {
        &self.service_date
    }

    pub fn has_snapshot(&self) -> bool {
        !self.text.is_empty()
    }

    /// 暂存正文；车次数从表头读取，无法得到正数时拒绝写入。
    pub fn stage_snapshot(
        &mut self,
        service_date: &str,
        text: &str,
        options: SnapshotWriteOptions,
    ) -> Result<SnapshotMeta, String> {
        if service_date != self.service_date {
            return Err(format!("暂存服务日不一致：{service_date}"));
        }
        if text.trim().is_empty() {
            return Err(format!("快照内容为空：{service_date}"));
        }
        let train_count = options
            .train_count
            .unwrap_or_else(|| count_timetable_trains(text));
        if train_count == 0 {
            return Err(format!("快照没有车次，拒绝写入：{service_date}"));
        }
        self.text = text.to_string();
        self.train_count = train_count;
        self.write_options = options;
        Ok(SnapshotMeta {
            service_date: service_date.to_string(),
            train_count,
            data_version: self.write_options.data_version.clone().unwrap_or_default(),
            fetched_at: self.write_options.fetched_at.clone().unwrap_or_default(),
            source: self.write_options.source.clone().unwrap_or_default(),
            revision: 0,
            content_hash: String::new(),
        })
    }

    /// 暂存一条逐车状态；服务日不一致立即失败，避免跨日串写。
    pub fn stage_status(&mut self, record: ServiceStatusRecord) -> Result<(), String> {
        if record.service_date != self.service_date {
            return Err(format!("状态服务日不一致：{}", record.service_date));
        }
        self.statuses.push(record);
        Ok(())
    }

    /// 暂存车次身份；格式不合法的记录在外壳落库阶段跳过。
    pub fn stage_identity(&mut self, record: TrainIdentityRecord) {
        self.identities.push(record);
    }

    pub fn stage_identities(
        &mut self,
        records: impl IntoIterator<Item = TrainIdentityRecord>,
    ) -> usize {
        let mut written = 0;
        for record in records {
            self.identities.push(record);
            written += 1;
        }
        written
    }

    /// 取走正文，暂存区立即清空；与 TypeScript 提交前 `splice(0)` 一致。
    pub fn take_snapshot(&mut self) -> Option<SnapshotDraft> {
        if self.text.is_empty() {
            return None;
        }
        let draft = SnapshotDraft {
            service_date: self.service_date.clone(),
            text: std::mem::take(&mut self.text),
            train_count: self.train_count,
            data_version: self.write_options.data_version.clone().unwrap_or_default(),
            fetched_at: self.write_options.fetched_at.clone().unwrap_or_default(),
            source: self.write_options.source.clone().unwrap_or_default(),
        };
        self.train_count = 0;
        self.write_options = SnapshotWriteOptions::default();
        Some(draft)
    }

    pub fn take_statuses(&mut self) -> Vec<ServiceStatusRecord> {
        std::mem::take(&mut self.statuses)
    }

    pub fn take_identities(&mut self) -> Vec<TrainIdentityRecord> {
        std::mem::take(&mut self.identities)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timetable(service_date: &str) -> String {
        format!(
            "离线数据版本：test\n开行日期：{}\n共计1趟\n\nG1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00\n",
            service_date.replace('-', "/")
        )
    }

    #[test]
    fn rejects_invalid_dates_empty_text_and_zero_trains() {
        assert!(StagedSnapshotCommit::new("2026-02-30").is_err());
        let mut staged = StagedSnapshotCommit::new("2026-12-05").unwrap();
        let error = staged
            .stage_snapshot("2026-12-05", "  ", SnapshotWriteOptions::default())
            .unwrap_err();
        assert!(error.contains("快照内容为空"));
        let empty = "共计0趟\n\n";
        let error = staged
            .stage_snapshot("2026-12-05", empty, SnapshotWriteOptions::default())
            .unwrap_err();
        assert!(error.contains("没有车次"));
        let error = staged
            .stage_snapshot(
                "2026-12-06",
                "G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00",
                SnapshotWriteOptions::default(),
            )
            .unwrap_err();
        assert!(error.contains("暂存服务日不一致"));
    }

    #[test]
    fn stages_snapshot_identity_and_status() {
        let mut staged = StagedSnapshotCommit::new("2026-12-05").unwrap();
        let meta = staged
            .stage_snapshot(
                "2026-12-05",
                &timetable("2026-12-05"),
                SnapshotWriteOptions {
                    source: Some("lulutong".to_string()),
                    ..SnapshotWriteOptions::default()
                },
            )
            .unwrap();
        assert_eq!(meta.train_count, 1);
        assert_eq!(meta.revision, 0);
        assert!(staged.has_snapshot());
        staged.stage_identity(TrainIdentityRecord::new(
            "G1",
            "2026-12-05",
            "24000000G10L",
            1,
            "12306",
        ));
        staged
            .stage_status(ServiceStatusRecord::new(
                "G1",
                "2026-12-05",
                RunStatus::Running,
                1,
                "12306",
            ))
            .unwrap();
        let draft = staged.take_snapshot().unwrap();
        assert_eq!(draft.train_count, 1);
        assert_eq!(draft.source, "lulutong");
        assert!(!staged.has_snapshot());
        assert_eq!(staged.take_identities().len(), 1);
        assert_eq!(staged.take_statuses()[0].status, RunStatus::Running);
        assert!(staged.take_statuses().is_empty());
    }

    #[test]
    fn derives_source_priorities() {
        assert_eq!(identity_source_priority("manual", None), 400);
        assert_eq!(identity_source_priority("12306-station-board", None), 100);
        assert_eq!(identity_source_priority("lulutong", None), 20);
        assert_eq!(identity_source_priority("other", None), 0);
        assert_eq!(identity_source_priority("other", Some(7)), 7);
        assert_eq!(service_status_source_priority("12306"), 100);
        assert_eq!(service_status_source_priority("lulutong"), 20);
        assert!(is_valid_train_no("24000000G10L"));
        assert!(!is_valid_train_no("nope"));
    }
}
