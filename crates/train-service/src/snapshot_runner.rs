//! 快照同步执行器：路由只做校验和并发保护，联网与写库在这里完成。

use std::path::PathBuf;

use train_core::{
    DEFAULT_SNAPSHOT_MAX_ATTEMPTS, SnapshotSyncReport, SnapshotSynchronizer, TrainStopStore,
    is_fresh,
};
use train_host::lulutong_update::LuLuTongMaterializer;
use train_host::snapshots::{
    DEFAULT_IDENTITY_BUDGET, IdentityFiller, SqliteSnapshotLedger, resolve_snapshot_db,
};

/// HTTP 侧默认的同步新鲜度，与 TypeScript `snapshotTtlMs` 默认值一致。
pub const SERVICE_SNAPSHOT_TTL_MS: i64 = 6 * 60 * 60 * 1000;

pub use train_host::search_run::{SnapshotSyncRequest, SnapshotSyncRunner};

pub struct LocalSnapshotSyncRunner {
    data_dir: PathBuf,
    cache_dir: PathBuf,
    ttl_ms: i64,
}

impl LocalSnapshotSyncRunner {
    pub fn new(data_dir: PathBuf, cache_dir: PathBuf, ttl_ms: i64) -> Self {
        Self {
            data_dir,
            cache_dir,
            ttl_ms,
        }
    }
}

impl SnapshotSyncRunner for LocalSnapshotSyncRunner {
    fn has(&self, service_date: &str) -> bool {
        let db_path = resolve_snapshot_db(&self.data_dir, None);
        SqliteSnapshotLedger::open(&db_path)
            .map(|ledger| TrainStopStore::has_snapshot(&ledger, service_date))
            .unwrap_or(false)
    }

    fn is_fresh(&self, service_date: &str, now_ms: i64) -> bool {
        let db_path = resolve_snapshot_db(&self.data_dir, None);
        let Ok(ledger) = SqliteSnapshotLedger::open(&db_path) else {
            return false;
        };
        if !TrainStopStore::has_snapshot(&ledger, service_date) {
            return false;
        }
        let Ok(day) = ledger.get_day(service_date) else {
            return false;
        };
        is_fresh(day.as_ref(), now_ms, self.ttl_ms)
    }

    fn sync(&self, request: &SnapshotSyncRequest) -> Result<SnapshotSyncReport, String> {
        let db_path = resolve_snapshot_db(&self.data_dir, None);
        let mut ledger = SqliteSnapshotLedger::open(&db_path).map_err(|error| error.to_string())?;
        let identity = IdentityFiller::new(
            db_path.clone(),
            self.cache_dir.clone(),
            DEFAULT_IDENTITY_BUDGET,
            |line| eprintln!("[snapshots] {line}"),
        );
        let materializer = LuLuTongMaterializer::new(
            self.cache_dir.clone(),
            self.data_dir.clone(),
            request.now_ms,
            false,
            |line| eprintln!("[snapshots] {line}"),
        );
        let mut sync = SnapshotSynchronizer::new(&mut ledger, materializer)
            .with_limits(self.ttl_ms, DEFAULT_SNAPSHOT_MAX_ATTEMPTS)
            .with_identity_filler(identity);
        sync.sync_window(
            &request.travel_date,
            request.days,
            request.budget,
            request.now_ms,
        )
    }
}
