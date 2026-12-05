//! 同步后的车次身份补全：导入站名电报码、找出缺失车次、按预算查询并写回。

use std::path::PathBuf;

use train_core::{TrainIdentityFiller, TrainIdentityRecord};

use super::{SqliteIdentityStore, import_station_codes_from_runtime};
use crate::train_identity;

/// 一次同步默认补多少趟车次身份；HTTP 与 CLI 共用。
pub const DEFAULT_IDENTITY_BUDGET: usize = 8;

/// 网络与数据库访问都留在外壳，核心只接收补全数量。
pub struct IdentityFiller {
    db_path: PathBuf,
    cache_dir: PathBuf,
    budget: usize,
    log: Box<dyn Fn(&str)>,
}

impl IdentityFiller {
    pub fn new(
        db_path: PathBuf,
        cache_dir: PathBuf,
        budget: usize,
        log: impl Fn(&str) + 'static,
    ) -> Self {
        Self {
            db_path,
            cache_dir,
            budget,
            log: Box::new(log),
        }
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
}

impl TrainIdentityFiller for IdentityFiller {
    fn fill_identities(&mut self, service_dates: &[String], now_ms: i64) -> Result<usize, String> {
        self.fill(service_dates, now_ms)
    }
}
