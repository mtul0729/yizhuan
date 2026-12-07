//! 单段在线增强：FFI 只做参数编排与 JSON 序列化。
//!
//! 网络、Cookie、pacing、缓存与失败降级全部复用 `train-host::online`；
//! 未配置在线来源时由客户端返回 `unavailable`，不会退回隐藏 host。

use std::path::Path;
use std::time::Duration;

use train_core::{dual_number_aliases, parse_online_query};
use train_host::data::load_dual_number_aliases;
use train_host::data_source;
use train_host::online::{ClientOptions, HttpTransport, OnlineClient, SqliteOnlineCache};
use train_host::online_consent;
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

#[cfg(test)]
mod tests {
    use super::query;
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
}
