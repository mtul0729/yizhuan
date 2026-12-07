//! 平台宿主适配层：文件、SQLite、网络与搜索编排。
//!
//! 业务语义留在 `train-core`；本 crate 只负责把文件系统、数据库与网络
//! 能力注入核心，供 CLI、本机服务与移动端外壳复用。

pub mod account;
pub mod api_audit;
pub mod blocking;
pub mod data;
pub mod data_source;
mod http_client;
mod lulutong_main_data;
pub mod lulutong_update;
pub mod manifest;
pub mod online;
pub mod online_consent;
pub mod pacing;
pub mod package_update;
pub mod provenance;
pub mod search;
pub mod search_discovery;
pub mod search_run;
pub mod service_status;
pub mod snapshots;
pub mod source_check;
pub mod station_board;
pub mod temp_supplement_runner;
pub mod train_identity;
pub mod train_stops;
pub mod update_runner;
pub mod upstream_signal;
mod urlencode;

/// 从 `t12.dat` 这类文件名提取分桶序号；不匹配时返回 `None`。
pub fn bucket_number(name: &str) -> Option<u32> {
    let lower = name.to_ascii_lowercase();
    let digits = lower.strip_prefix('t')?.strip_suffix(".dat")?;
    if digits.is_empty() || !digits.chars().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}
