//! 单段在线增强：FFI 只做参数编排与 JSON 序列化。
//!
//! 网络、Cookie、pacing、缓存与失败降级全部复用 `train-host::online`；
//! 未配置在线来源时由客户端返回 `unavailable`，不会退回隐藏 host。

use std::path::Path;
use std::time::Duration;

use train_core::{RunStatus, dual_number_aliases, is_iso_date, parse_online_query};
use train_host::data::load_dual_number_aliases;
use train_host::data_source;
use train_host::online::{ClientOptions, HttpTransport, OnlineClient, SqliteOnlineCache};
use train_host::online_consent;
use train_host::service_status::check_train_running_with_timeout;
use train_host::snapshots::resolve_snapshot_db;

use crate::{FfiError, failure, runtime};

pub(crate) fn query(
    data_dir: &Path,
    train: &str,
    date: &str,
    from: &str,
    to: &str,
) -> Result<String, FfiError> {
    query_with_timeout(data_dir, train, date, from, to, 12_000)
}

pub(crate) fn query_with_timeout(
    data_dir: &Path,
    train: &str,
    date: &str,
    from: &str,
    to: &str,
    timeout_ms: u32,
) -> Result<String, FfiError> {
    let query = parse_online_query(train, date, from, to).map_err(FfiError::new)?;
    online_consent::ensure_enabled_sync(data_dir).map_err(FfiError::new)?;
    let aliases = load_dual_number_aliases(data_dir);
    let origins = data_source::default_origins();
    let mut client = OnlineClient::new(
        HttpTransport,
        ClientOptions {
            origins,
            ..ClientOptions::default()
        },
    );
    let db_path = resolve_snapshot_db(data_dir, None);
    if db_path.is_file()
        && let Ok(cache) =
            SqliteOnlineCache::open(&db_path, jiff::Timestamp::now().as_millisecond())
    {
        client = client.with_cache(Box::new(cache));
    }
    let runtime = runtime()?;
    let timeout = Duration::from_millis(u64::from(timeout_ms.clamp(100, 120_000)));
    let result = runtime.block_on(async {
        tokio::time::timeout(
            timeout,
            client.query_with_aliases(&query, dual_number_aliases(&aliases, &query.train)),
        )
        .await
    });
    let result = result.map_err(|_| FfiError::new("在线查询超时，可稍后重试"))?;
    serde_json::to_string(&result).map_err(failure)
}

/// 查询单趟车是否开行；网络失败、来源缺失或超时统一返回 `unknown`。
pub(crate) fn train_run_status(
    data_dir: &Path,
    train: &str,
    date: &str,
    timeout_ms: u32,
) -> Result<String, FfiError> {
    let train = train.trim();
    let date = date.trim();
    if train.is_empty() || !is_iso_date(date) {
        return Err(FfiError::new("车次或乘车日期无效"));
    }
    online_consent::ensure_enabled_sync(data_dir).map_err(FfiError::new)?;
    let origins = data_source::default_origins();
    let status = check_train_running_with_timeout(
        &origins,
        train,
        date,
        u64::from(timeout_ms.clamp(500, 5_000)),
    );
    let status = match status {
        RunStatus::Running => "running",
        RunStatus::Stopped => "stopped",
        RunStatus::Unknown => "unknown",
    };
    Ok(serde_json::json!({ "status": status }).to_string())
}

#[cfg(test)]
mod tests {
    use super::{query, train_run_status};
    use std::path::Path;

    #[test]
    fn rejects_invalid_query_before_touching_the_network() {
        let error = query(
            Path::new("/nonexistent/yizhuan-ffi-test"),
            "",
            "2026-12-07",
            "A",
            "B",
        )
        .unwrap_err();
        assert!(error.message().contains("车次"));
    }

    #[test]
    fn disabled_by_default_and_does_not_touch_network() {
        let error = query(
            Path::new("/nonexistent/yizhuan-ffi-test"),
            "G1",
            "2026-12-07",
            "北京南",
            "上海虹桥",
        )
        .unwrap_err();
        assert!(error.message().contains("默认关闭"));
    }

    #[test]
    fn run_status_requires_online_consent() {
        let error = train_run_status(
            Path::new("/nonexistent/yizhuan-ffi-test"),
            "G1",
            "2026-12-10",
            3_000,
        )
        .unwrap_err();
        assert!(error.message().contains("默认关闭"));
    }

    #[test]
    fn run_status_rejects_invalid_date_and_train() {
        let invalid_date = train_run_status(
            Path::new("/nonexistent/yizhuan-ffi-test"),
            "G1",
            "2026/12/10",
            3_000,
        )
        .unwrap_err();
        assert!(invalid_date.message().contains("无效"));

        let empty_train = train_run_status(
            Path::new("/nonexistent/yizhuan-ffi-test"),
            "  ",
            "2026-12-10",
            3_000,
        )
        .unwrap_err();
        assert!(empty_train.message().contains("无效"));
    }
}
