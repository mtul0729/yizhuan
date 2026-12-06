//! 同步后的车次身份补全：导入站名电报码、找出缺失车次、按预算查询并写回。

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use train_core::{TrainIdentityFiller, TrainIdentityRecord};

use super::{SqliteIdentityStore, import_station_codes_from_runtime};
use crate::blocking::{BlockingBridge, TokioBlockingBridge, run as blocking_run};
use crate::data_source::UpstreamOrigins;
use crate::train_identity;

/// 一次同步默认补多少趟车次身份；HTTP 与 CLI 共用。
pub const DEFAULT_IDENTITY_BUDGET: usize = 8;

/// 网络与数据库访问都留在外壳，核心只接收补全数量。
pub struct IdentityFiller {
    db_path: PathBuf,
    cache_dir: PathBuf,
    budget: usize,
    origins: UpstreamOrigins,
    log: Arc<dyn Fn(&str) + Send + Sync>,
    bridge: Arc<dyn BlockingBridge>,
}

impl IdentityFiller {
    pub fn new(
        db_path: PathBuf,
        cache_dir: PathBuf,
        budget: usize,
        origins: UpstreamOrigins,
        log: impl Fn(&str) + Send + Sync + 'static,
    ) -> Self {
        Self {
            db_path,
            cache_dir,
            budget,
            origins,
            log: Arc::new(log),
            bridge: Arc::new(TokioBlockingBridge),
        }
    }

    /// 让服务端复用进程级有界池；默认实现直接走 tokio 的 blocking 池。
    pub fn with_blocking_bridge(mut self, bridge: Arc<dyn BlockingBridge>) -> Self {
        self.bridge = bridge;
        self
    }

    pub fn fill(&self, service_dates: &[String], now_ms: i64) -> Result<usize, String> {
        let store = SqliteIdentityStore::open(&self.db_path).map_err(|error| error.to_string())?;
        import_station_codes_from_runtime(&store, &self.cache_dir, now_ms)
            .map_err(|error| error.to_string())?;
        if service_dates.is_empty() {
            return Ok(0);
        }
        let mut remaining = self.budget;
        let mut written = 0usize;
        for service_date in service_dates {
            if remaining == 0 {
                break;
            }
            let codes = store
                .status_codes(service_date, 2000)
                .map_err(|error| error.to_string())?;
            if codes.is_empty() {
                continue;
            }
            let existing = store
                .read_many_trains(&codes, service_date)
                .map_err(|error| error.to_string())?;
            let missing: Vec<String> = codes
                .iter()
                .filter(|code| !existing.contains(*code))
                .cloned()
                .collect();
            if missing.is_empty() {
                continue;
            }
            let mut log = |line: &str| (self.log)(line);
            let fetch = train_identity::fetch_train_numbers_with_usage(
                &self.origins,
                &missing,
                service_date,
                remaining,
                &mut log,
            );
            remaining = remaining.saturating_sub(fetch.queries);
            if fetch.found.is_empty() {
                continue;
            }
            let revision = store
                .snapshot_revision(service_date)
                .map_err(|error| error.to_string())?;
            let checked_at = jiff::Timestamp::now().as_millisecond();
            let records: Vec<TrainIdentityRecord> = fetch
                .found
                .iter()
                .map(|(train_code, train_no)| {
                    let mut record = TrainIdentityRecord::new(
                        train_code,
                        service_date,
                        train_no,
                        checked_at,
                        "12306-search",
                    );
                    record.snapshot_revision = Some(revision);
                    record
                })
                .collect();
            store
                .write_trains(&records)
                .map_err(|error| error.to_string())?;
            written += fetch.found.len();
        }
        if written > 0 {
            (self.log)(&format!("已补 {written} 趟车次身份（train_no）"));
        }
        Ok(written)
    }

    /// 异步补全：SQLite 与站名文件导入走阻塞桥，12306 请求直接 `await`。
    pub async fn fill_async(&self, service_dates: &[String], now_ms: i64) -> Result<usize, String> {
        let store = {
            let db_path = self.db_path.clone();
            let cache_dir = self.cache_dir.clone();
            blocking_run(self.bridge.as_ref(), move || -> Result<_, String> {
                let store =
                    SqliteIdentityStore::open(&db_path).map_err(|error| error.to_string())?;
                import_station_codes_from_runtime(&store, &cache_dir, now_ms)
                    .map_err(|error| error.to_string())?;
                Ok(store)
            })
            .await??
        };
        let store = Arc::new(Mutex::new(store));
        if service_dates.is_empty() {
            return Ok(0);
        }
        let mut remaining = self.budget;
        let mut written = 0usize;
        for service_date in service_dates {
            if remaining == 0 {
                break;
            }
            let codes = {
                let store = Arc::clone(&store);
                let service_date = service_date.clone();
                blocking_run(self.bridge.as_ref(), move || {
                    store
                        .lock()
                        .map_err(|_| "身份库锁已中毒".to_string())?
                        .status_codes(&service_date, 2000)
                        .map_err(|error| error.to_string())
                })
                .await??
            };
            if codes.is_empty() {
                continue;
            }
            let existing = {
                let store = Arc::clone(&store);
                let service_date = service_date.clone();
                let codes = codes.clone();
                blocking_run(self.bridge.as_ref(), move || {
                    store
                        .lock()
                        .map_err(|_| "身份库锁已中毒".to_string())?
                        .read_many_trains(&codes, &service_date)
                        .map_err(|error| error.to_string())
                })
                .await??
            };
            let missing: Vec<String> = codes
                .iter()
                .filter(|code| !existing.contains(*code))
                .cloned()
                .collect();
            if missing.is_empty() {
                continue;
            }
            let mut log = |line: &str| (self.log)(line);
            let fetch = train_identity::fetch_train_numbers_with_usage_async(
                &self.origins,
                &missing,
                service_date,
                remaining,
                &mut log,
            )
            .await;
            remaining = remaining.saturating_sub(fetch.queries);
            if fetch.found.is_empty() {
                continue;
            }
            let revision = {
                let store = Arc::clone(&store);
                let service_date = service_date.clone();
                blocking_run(self.bridge.as_ref(), move || {
                    store
                        .lock()
                        .map_err(|_| "身份库锁已中毒".to_string())?
                        .snapshot_revision(&service_date)
                        .map_err(|error| error.to_string())
                })
                .await??
            };
            let checked_at = jiff::Timestamp::now().as_millisecond();
            let records: Vec<TrainIdentityRecord> = fetch
                .found
                .iter()
                .map(|(train_code, train_no)| {
                    let mut record = TrainIdentityRecord::new(
                        train_code,
                        service_date,
                        train_no,
                        checked_at,
                        "12306-search",
                    );
                    record.snapshot_revision = Some(revision);
                    record
                })
                .collect();
            {
                let store = Arc::clone(&store);
                blocking_run(self.bridge.as_ref(), move || {
                    store
                        .lock()
                        .map_err(|_| "身份库锁已中毒".to_string())?
                        .write_trains(&records)
                        .map_err(|error| error.to_string())
                })
                .await??;
            }
            written += fetch.found.len();
        }
        if written > 0 {
            (self.log)(&format!("已补 {written} 趟车次身份（train_no）"));
        }
        Ok(written)
    }
}

impl TrainIdentityFiller for IdentityFiller {
    fn fill_identities(&mut self, service_dates: &[String], now_ms: i64) -> Result<usize, String> {
        self.fill(service_dates, now_ms)
    }
}
