//! 快照同步执行器：路由只做校验和并发保护，联网与写库在这里完成。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use train_core::{
    DEFAULT_SNAPSHOT_MAX_ATTEMPTS, SnapshotSyncReport, SnapshotSynchronizer, TrainStopStore,
    is_fresh, snapshot_window,
};
use train_host::blocking::{BlockingBridge, run as blocking_run};
use train_host::data_source::UpstreamOrigins;
use train_host::lulutong_update::{
    AsyncNetworkBridge, LuLuTongMaterializer, PreparedUpdate, prepare_update_async,
};
use train_host::snapshots::{
    DEFAULT_IDENTITY_BUDGET, IdentityFiller, SqliteSnapshotLedger, resolve_snapshot_db,
};

/// HTTP 侧默认的同步新鲜度，与 TypeScript `snapshotTtlMs` 默认值一致。
pub const SERVICE_SNAPSHOT_TTL_MS: i64 = 6 * 60 * 60 * 1000;

pub use train_host::search_run::{
    AsyncSnapshotSyncRunner, SnapshotSyncRequest, SnapshotSyncRunner,
};

pub struct LocalSnapshotSyncRunner {
    data_dir: PathBuf,
    cache_dir: PathBuf,
    ttl_ms: i64,
    origins: UpstreamOrigins,
    bridge: Arc<dyn BlockingBridge>,
}

impl LocalSnapshotSyncRunner {
    pub fn new(
        data_dir: PathBuf,
        cache_dir: PathBuf,
        ttl_ms: i64,
        origins: UpstreamOrigins,
        bridge: Arc<dyn BlockingBridge>,
    ) -> Self {
        Self {
            data_dir,
            cache_dir,
            ttl_ms,
            origins,
            bridge,
        }
    }
}

#[async_trait]
impl AsyncSnapshotSyncRunner for LocalSnapshotSyncRunner {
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

    async fn sync(&self, request: SnapshotSyncRequest) -> Result<SnapshotSyncReport, String> {
        let needs_prepare = request.budget > 0 && !self.window_is_fresh(&request);
        let prepared = if needs_prepare {
            let log = |line: &str| eprintln!("[snapshots] {line}");
            Some(
                prepare_update_async(&AsyncNetworkBridge, &self.cache_dir, &self.data_dir, &log)
                    .await
                    .map_err(|error| format!("预取离线数据失败：{error}"))?,
            )
        } else {
            None
        };
        let data_dir = self.data_dir.clone();
        let cache_dir = self.cache_dir.clone();
        let ttl_ms = self.ttl_ms;
        let bridge = Arc::clone(&self.bridge);
        let now_ms = request.now_ms;
        let report = blocking_run(bridge.as_ref(), move || {
            sync_window(&data_dir, &cache_dir, ttl_ms, &request, prepared)
        })
        .await??;
        let db_path = resolve_snapshot_db(&self.data_dir, None);
        let identity = IdentityFiller::new(
            db_path,
            self.cache_dir.clone(),
            DEFAULT_IDENTITY_BUDGET,
            self.origins.clone(),
            |line| eprintln!("[snapshots] {line}"),
        )
        .with_blocking_bridge(Arc::clone(&self.bridge));
        let identities = identity
            .fill_async(&report.refreshed, now_ms)
            .await
            .map_err(|error| format!("补车次身份失败：{error}"))?;
        Ok(SnapshotSyncReport {
            identities,
            ..report
        })
    }
}

impl LocalSnapshotSyncRunner {
    fn window_is_fresh(&self, request: &SnapshotSyncRequest) -> bool {
        let window = snapshot_window(&request.travel_date, request.days);
        window
            .dates
            .iter()
            .all(|date| self.is_fresh(date, request.now_ms))
    }
}

fn sync_window(
    data_dir: &Path,
    cache_dir: &Path,
    ttl_ms: i64,
    request: &SnapshotSyncRequest,
    prepared: Option<PreparedUpdate>,
) -> Result<SnapshotSyncReport, String> {
    let db_path = resolve_snapshot_db(data_dir, None);
    let mut ledger = SqliteSnapshotLedger::open(&db_path).map_err(|error| error.to_string())?;
    let mut materializer = LuLuTongMaterializer::new(
        cache_dir.to_path_buf(),
        data_dir.to_path_buf(),
        request.now_ms,
        false,
        |line| eprintln!("[snapshots] {line}"),
    );
    if let Some(prepared) = prepared {
        materializer = materializer.with_prepared(prepared);
        if let Err(error) = materializer.install_prepared_archive() {
            eprintln!("[snapshots] 解包离线数据失败：{error}");
        }
    }
    let mut sync = SnapshotSynchronizer::new(&mut ledger, materializer)
        .with_limits(ttl_ms, DEFAULT_SNAPSHOT_MAX_ATTEMPTS)
        .with_force(request.force);
    sync.sync_window(
        &request.travel_date,
        request.days,
        request.budget,
        request.now_ms,
    )
}
