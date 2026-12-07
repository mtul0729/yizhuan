//! 单段在线增强：FFI 只做参数编排与 JSON 序列化。
//!
//! 网络、Cookie、pacing、缓存与失败降级全部复用 `train-host::online`；
//! 未配置在线来源时由客户端返回 `unavailable`，不会退回隐藏 host。

use std::path::Path;

use train_core::{dual_number_aliases, parse_online_query};
use train_host::data::load_dual_number_aliases;
use train_host::data_source;
use train_host::online::{ClientOptions, HttpTransport, OnlineClient, SqliteOnlineCache};
use train_host::snapshots::resolve_snapshot_db;

use crate::{FfiError, failure, runtime};

pub(crate) fn query(
    data_dir: &Path,
    train: &str,
    date: &str,
    from: &str,
    to: &str,
) -> Result<String, FfiError> {
    let query = parse_online_query(train, date, from, to).map_err(FfiError::new)?;
    let aliases = load_dual_number_aliases(data_dir);
    let origins = data_source::load_cached_origins(data_dir).unwrap_or_default();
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
    let result = runtime
        .block_on(client.query_with_aliases(&query, dual_number_aliases(&aliases, &query.train)));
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
    fn missing_origins_degrade_to_unavailable_json() {
        let raw = query(
            Path::new("/nonexistent/yizhuan-ffi-test"),
            "G1",
            "2026-12-07",
            "北京南",
            "上海虹桥",
        )
        .expect("降级结果仍应返回 JSON");
        let value: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(value["train"], "G1");
        assert_eq!(value["availability"]["status"], "unavailable");
        assert_eq!(value["punctuality"]["status"], "unavailable");
    }
}
