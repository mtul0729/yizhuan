pub(super) use train_host::snapshots::import_station_codes_from_runtime;

pub(super) fn format_timestamp_ms(now_ms: i64) -> String {
    jiff::Timestamp::from_millisecond(now_ms)
        .map(|timestamp| timestamp.to_string())
        .unwrap_or_else(|_| now_ms.to_string())
}
