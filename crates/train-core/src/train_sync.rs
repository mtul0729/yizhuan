//! 单趟局部同步：只拉一趟车的停站，与本地合并后的正文逐站对比。
//!
//! 只写 `train_override`，不重写整日正文；相同结果只刷新核验时间。
//! 取不到停站、停站明显偏少或缺少 `train_no` 时一律保留本地数据。

use crate::dated_snapshots::is_iso_date;
use crate::service_calendar::base_code;
use crate::snapshot_identity::station_key_of;
use crate::train_override::{
    align_train_stop_names, build_train_block, parse_train_block_stops, parse_train_stop_lines,
    read_train_block, same_train_stops,
};

/// 单趟同步的最终动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrainStopSyncAction {
    Created,
    Updated,
    Unchanged,
    Skipped,
    Failed,
}

impl TrainStopSyncAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Updated => "updated",
            Self::Unchanged => "unchanged",
            Self::Skipped => "skipped",
            Self::Failed => "failed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrainStopSyncResult {
    pub service_date: String,
    pub train_code: String,
    pub train_no: String,
    pub action: TrainStopSyncAction,
    pub stops: usize,
    pub revision: i64,
    pub reason: String,
}

/// 写入一条车次覆盖的输入。
pub struct TrainStopOverride<'a> {
    pub service_date: &'a str,
    pub train_code: &'a str,
    pub train_no: &'a str,
    pub text: String,
    pub source: &'a str,
    pub source_priority: i64,
    pub checked_at: String,
    /// 批量写入时先不重建按站索引，由调用方最后统一重建。
    pub rebuild_index: bool,
}

/// 单趟同步需要的最小存储能力；SQLite / 内存实现由外壳提供。
pub trait TrainStopStore {
    fn has_snapshot(&self, service_date: &str) -> bool;
    /// 返回已合并按车次覆盖的整日正文。
    fn snapshot_text(&self, service_date: &str) -> Result<Option<String>, String>;
    /// 省略 `train_no` 时从车次身份表读取。
    fn read_train_no(&self, service_date: &str, train_code: &str) -> Option<String>;
    /// 写入覆盖并返回该覆盖块的 revision。
    fn write_train_override(&mut self, record: TrainStopOverride<'_>) -> Result<i64, String>;
    /// 批量写入覆盖后统一重建按站索引；内存实现可保持无操作。
    fn rebuild_station_index(&mut self, _service_date: &str) -> Result<(), String> {
        Ok(())
    }
}

pub struct TrainStopSyncOptions<'a> {
    pub service_date: &'a str,
    pub train_code: &'a str,
    /// 省略时从车次身份表读取；仍缺失则跳过。
    pub train_no: Option<&'a str>,
    pub source: &'a str,
    pub source_priority: i64,
    pub now_ms: i64,
    /// 只保留按顺序经过该区间的车次；用于车站大屏发现的候选过滤。
    pub require_sequence: Option<(&'a str, &'a str)>,
    /// 批量写入时先不重建按站索引，由调用方最后统一重建。
    pub defer_index: bool,
}

fn base_result(
    service_date: &str,
    train_code: &str,
    action: TrainStopSyncAction,
) -> TrainStopSyncResult {
    TrainStopSyncResult {
        service_date: service_date.to_string(),
        train_code: train_code.to_string(),
        train_no: String::new(),
        action,
        stops: 0,
        revision: 0,
        reason: String::new(),
    }
}

/// 同步一趟车的停站；网络访问通过调用方注入的 `fetch_stops` 完成。
///
/// 参数错误直接返回错误；缺快照、缺 `train_no`、取数失败或停站不可用时
/// 返回带原因的结果，与 TypeScript `syncTrainStops` 一致。
pub fn sync_train_stops<F>(
    options: &TrainStopSyncOptions<'_>,
    store: &mut impl TrainStopStore,
    fetch_stops: F,
) -> Result<TrainStopSyncResult, String>
where
    F: FnOnce(&str, &str) -> Result<Vec<String>, String>,
{
    let service_date = options.service_date;
    let display_code = options.train_code.trim().to_uppercase();
    let code = base_code(&display_code);
    if !is_iso_date(service_date) {
        return Err(format!("服务日不合法：{service_date}"));
    }
    if code.is_empty() {
        return Err(format!("车次不合法：{}", options.train_code));
    }
    let mut result = base_result(service_date, &code, TrainStopSyncAction::Skipped);
    if !store.has_snapshot(service_date) {
        result.reason = "该服务日没有快照，先运行 snapshots sync".to_string();
        return Ok(result);
    }

    let mut train_no = options.train_no.unwrap_or("").trim().to_string();
    if train_no.is_empty() {
        train_no = store
            .read_train_no(service_date, &code)
            .unwrap_or_default()
            .trim()
            .to_string();
    }
    if train_no.is_empty() {
        result.reason = "缺少 train_no；先运行 snapshots identity 或传 --train-no".to_string();
        return Ok(result);
    }
    result.train_no = train_no.clone();

    let fetched_lines = match fetch_stops(&train_no, service_date) {
        Ok(lines) => lines,
        Err(error) => {
            result.action = TrainStopSyncAction::Failed;
            result.reason = format!("停站请求失败：{error}");
            return Ok(result);
        }
    };
    let fetched = parse_train_stop_lines(&fetched_lines);
    if fetched.len() < 2 {
        result.action = TrainStopSyncAction::Failed;
        result.reason = "12306 没有返回完整停站".to_string();
        return Ok(result);
    }
    if let Some((from, to)) = options.require_sequence {
        let from_key = station_key_of(from);
        let to_key = station_key_of(to);
        let from_index = fetched
            .iter()
            .position(|stop| station_key_of(&stop.station) == from_key);
        let to_index = fetched
            .iter()
            .position(|stop| station_key_of(&stop.station) == to_key);
        let in_sequence = matches!((from_index, to_index), (Some(from), Some(to)) if from < to);
        if !in_sequence {
            result.action = TrainStopSyncAction::Skipped;
            result.stops = fetched.len();
            result.reason = "停站不经过查询区间".to_string();
            return Ok(result);
        }
    }

    let snapshot_text = store.snapshot_text(service_date)?;
    let local_block = snapshot_text
        .as_deref()
        .and_then(|text| read_train_block(text, &code));
    let local = local_block
        .as_deref()
        .map(parse_train_block_stops)
        .unwrap_or_default();
    if local.len() >= 6 && fetched.len() * 2 < local.len() {
        result.action = TrainStopSyncAction::Skipped;
        result.stops = fetched.len();
        result.reason = format!(
            "12306 返回停站明显少于本地（{}/{}），保留本地",
            fetched.len(),
            local.len()
        );
        return Ok(result);
    }

    let aligned = align_train_stop_names(&local, &fetched);
    if local_block.is_some() && same_train_stops(&local, &aligned) {
        result.action = TrainStopSyncAction::Unchanged;
        result.stops = aligned.len();
        result.reason = "与本地停站一致".to_string();
        return Ok(result);
    }

    let checked_at = jiff::Timestamp::from_millisecond(options.now_ms)
        .map_err(|error| format!("核验时间不合法：{error}"))?
        .to_string();
    let text = build_train_block(&display_code, &train_no, &aligned);
    let revision = store.write_train_override(TrainStopOverride {
        service_date,
        train_code: &code,
        train_no: &train_no,
        text,
        source: options.source,
        source_priority: options.source_priority,
        checked_at,
        rebuild_index: !options.defer_index,
    })?;
    let (action, reason) = if local_block.is_some() {
        (TrainStopSyncAction::Updated, "更新停站")
    } else {
        (TrainStopSyncAction::Created, "补齐缺失车次")
    };
    result.action = action;
    result.stops = aligned.len();
    result.revision = revision;
    result.reason = reason.to_string();
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Written {
        service_date: String,
        train_code: String,
        train_no: String,
        text: String,
        source: String,
        source_priority: i64,
        checked_at: String,
        rebuild_index: bool,
    }

    struct FakeStore {
        text: Option<String>,
        train_no: Option<String>,
        written: Option<Written>,
        revision: i64,
    }

    impl FakeStore {
        fn with_text(text: &str) -> Self {
            Self {
                text: Some(text.to_string()),
                train_no: None,
                written: None,
                revision: 7,
            }
        }
    }

    impl TrainStopStore for FakeStore {
        fn has_snapshot(&self, _service_date: &str) -> bool {
            self.text.is_some()
        }

        fn snapshot_text(&self, _service_date: &str) -> Result<Option<String>, String> {
            Ok(self.text.clone())
        }

        fn read_train_no(&self, _service_date: &str, _train_code: &str) -> Option<String> {
            self.train_no.clone()
        }

        fn write_train_override(&mut self, record: TrainStopOverride<'_>) -> Result<i64, String> {
            self.written = Some(Written {
                service_date: record.service_date.to_string(),
                train_code: record.train_code.to_string(),
                train_no: record.train_no.to_string(),
                text: record.text,
                source: record.source.to_string(),
                source_priority: record.source_priority,
                checked_at: record.checked_at,
                rebuild_index: record.rebuild_index,
            });
            Ok(self.revision)
        }
    }

    const NOW: i64 = 1_798_761_600_000;

    fn options<'a>(
        date: &'a str,
        code: &'a str,
        train_no: Option<&'a str>,
    ) -> TrainStopSyncOptions<'a> {
        TrainStopSyncOptions {
            service_date: date,
            train_code: code,
            train_no,
            source: "12306",
            source_priority: 100,
            now_ms: NOW,
            require_sequence: None,
            defer_index: false,
        }
    }

    fn header(body: &str) -> String {
        format!("离线数据版本：test\n开行日期：2026/12/05\n共计1趟\n\n{body}")
    }

    #[test]
    fn creates_missing_train_and_writes_override() {
        let mut store =
            FakeStore::with_text(&header("G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00\n"));
        let result = sync_train_stops(
            &options("2026-12-05", "g2", Some("24000000G20L")),
            &mut store,
            |train_no, date| {
                assert_eq!(train_no, "24000000G20L");
                assert_eq!(date, "2026-12-05");
                Ok(vec![
                    "甲\t08:00\t08:00".to_string(),
                    "乙\t09:00\t09:00".to_string(),
                    "丙\t10:00\t10:00".to_string(),
                ])
            },
        )
        .unwrap();
        assert_eq!(result.action, TrainStopSyncAction::Created);
        assert_eq!(result.train_code, "G2");
        assert_eq!(result.stops, 3);
        assert_eq!(result.revision, 7);
        let written = store.written.unwrap();
        assert_eq!(written.train_code, "G2");
        assert_eq!(written.train_no, "24000000G20L");
        assert!(
            written
                .text
                .starts_with("@train_no 24000000G20L\nG2\n甲\t08:00\t08:00")
        );
        assert!(written.rebuild_index);
        assert_eq!(written.source_priority, 100);
    }

    #[test]
    fn unchanged_stops_keep_local_names_without_writing() {
        let text = header("G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00\n");
        let mut store = FakeStore::with_text(&text);
        let result = sync_train_stops(
            &options("2026-12-05", "G1", Some("24000000G10L")),
            &mut store,
            |_, _| {
                Ok(vec![
                    "甲\t8:00\t8:00".to_string(),
                    "乙\t10:00\t10:00".to_string(),
                ])
            },
        )
        .unwrap();
        assert_eq!(result.action, TrainStopSyncAction::Unchanged);
        assert_eq!(result.stops, 2);
        assert!(store.written.is_none());
    }

    #[test]
    fn changed_stops_update_override_and_keep_local_names() {
        let text = header("G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00\n");
        let mut store = FakeStore::with_text(&text);
        let result = sync_train_stops(
            &options("2026-12-05", "G1", Some("24000000G10L")),
            &mut store,
            |_, _| {
                Ok(vec![
                    "甲\t08:10\t08:10".to_string(),
                    "乙\t10:10\t10:10".to_string(),
                ])
            },
        )
        .unwrap();
        assert_eq!(result.action, TrainStopSyncAction::Updated);
        let written = store.written.unwrap();
        assert!(written.text.contains("甲站\t08:10\t08:10"));
        assert!(written.text.contains("乙站\t10:10\t10:10"));
    }

    #[test]
    fn skips_when_fetched_stops_do_not_cover_the_query_sequence() {
        let mut store =
            FakeStore::with_text(&header("G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00\n"));
        let mut opts = options("2026-12-05", "G1", Some("24000000G10L"));
        opts.require_sequence = Some(("甲", "丁"));
        let result = sync_train_stops(&opts, &mut store, |_, _| {
            Ok(vec![
                "甲\t08:00\t08:00".to_string(),
                "乙\t10:00\t10:00".to_string(),
            ])
        })
        .unwrap();
        assert_eq!(result.action, TrainStopSyncAction::Skipped);
        assert_eq!(result.reason, "停站不经过查询区间");
        assert!(store.written.is_none());
    }

    #[test]
    fn sparse_fetched_stops_keep_local_data() {
        let text = header(
            "G1\n甲站\t08:00\t08:00\n乙站\t09:00\t09:00\n丙站\t10:00\t10:00\n\
             丁站\t11:00\t11:00\n戊站\t12:00\t12:00\n己站\t13:00\t13:00\n",
        );
        let mut store = FakeStore::with_text(&text);
        let result = sync_train_stops(
            &options("2026-12-05", "G1", Some("24000000G10L")),
            &mut store,
            |_, _| {
                Ok(vec![
                    "甲\t08:00\t08:00".to_string(),
                    "己\t13:00\t13:00".to_string(),
                ])
            },
        )
        .unwrap();
        assert_eq!(result.action, TrainStopSyncAction::Skipped);
        assert_eq!(result.reason, "12306 返回停站明显少于本地（2/6），保留本地");
        assert!(store.written.is_none());
    }

    #[test]
    fn reports_missing_identity_and_fetch_failure_without_writing() {
        let mut store =
            FakeStore::with_text(&header("G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00\n"));
        let missing = sync_train_stops(&options("2026-12-05", "G1", None), &mut store, |_, _| {
            panic!("缺少 train_no 时不应请求停站")
        })
        .unwrap();
        assert_eq!(missing.action, TrainStopSyncAction::Skipped);
        assert!(missing.reason.contains("缺少 train_no"));

        store.train_no = Some("24000000G10L".to_string());
        let failed = sync_train_stops(&options("2026-12-05", "G1", None), &mut store, |_, _| {
            Err("连接超时".to_string())
        })
        .unwrap();
        assert_eq!(failed.action, TrainStopSyncAction::Failed);
        assert_eq!(failed.reason, "停站请求失败：连接超时");
        assert!(store.written.is_none());
    }

    #[test]
    fn rejects_invalid_date_or_train_code() {
        let mut store =
            FakeStore::with_text(&header("G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00\n"));
        assert!(
            sync_train_stops(
                &options("2026/12/05", "G1", Some("x")),
                &mut store,
                |_, _| { panic!("非法服务日不应请求停站") }
            )
            .is_err()
        );
        assert!(
            sync_train_stops(&options("2026-12-05", "", Some("x")), &mut store, |_, _| {
                panic!("非法车次不应请求停站")
            })
            .is_err()
        );
    }
}
