//! 搜索端口的服务端实现：按查询补全与 12306 停运核验。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use train_core::StoppedVerifier;
use train_host::data_source::UpstreamOrigins;
use train_host::search_discovery::{
    AsyncQueryDiscovery, AsyncQueryDiscoveryPort, QueryDiscovery, QueryDiscoveryPort,
};
use train_host::search_run::AsyncVerifierPort;
use train_host::service_status::{NetworkStoppedVerifier, ServiceStatusStore, deferred_verifier};
use train_host::snapshots::{SqliteIdentityStore, resolve_snapshot_db};

pub use train_host::search_run::{
    DEFAULT_SEARCH_SYNC_RETRY_MS, DEFAULT_SERVICE_SNAPSHOT_BUDGET, SearchPorts, SearchSettings,
    SnapshotSyncRequest, SnapshotSyncRunner, SyncOutcome, SyncStatus, prepare_snapshot,
};

pub struct LocalSearchPorts {
    data_dir: PathBuf,
    runtime_dir: PathBuf,
    discover_missing: bool,
    discovery_budget: usize,
    origins: UpstreamOrigins,
    bridge: Arc<dyn train_host::blocking::BlockingBridge>,
}

impl LocalSearchPorts {
    pub fn new(
        data_dir: &Path,
        cache_dir: &Path,
        discover_missing: bool,
        discovery_budget: usize,
        origins: UpstreamOrigins,
    ) -> Self {
        Self {
            data_dir: data_dir.to_path_buf(),
            runtime_dir: cache_dir.join("runtime"),
            discover_missing,
            discovery_budget,
            origins,
            bridge: Arc::new(crate::blocking::ServiceBlockingBridge),
        }
    }
}

impl SearchPorts for LocalSearchPorts {
    fn discovery(
        &self,
        _service_date: &str,
        _from_id: usize,
        _to_id: usize,
    ) -> Option<Box<dyn QueryDiscoveryPort + Send>> {
        if !self.discover_missing || self.discovery_budget == 0 {
            return None;
        }
        let db_path = resolve_snapshot_db(&self.data_dir, None);
        if !db_path.is_file() {
            return None;
        }
        let now_ms = jiff::Timestamp::now().as_millisecond();
        match QueryDiscovery::open(
            &db_path,
            &self.runtime_dir,
            self.discovery_budget,
            now_ms,
            self.origins.clone(),
        ) {
            Ok(discovery) => Some(Box::new(discovery)),
            Err(error) => {
                eprintln!("按查询补全不可用（不影响搜索）：{error}");
                None
            }
        }
    }

    fn discovery_async(
        &self,
        _service_date: &str,
        _from_id: usize,
        _to_id: usize,
    ) -> Option<Box<dyn AsyncQueryDiscoveryPort + Send>> {
        if !self.discover_missing || self.discovery_budget == 0 {
            return None;
        }
        let db_path = resolve_snapshot_db(&self.data_dir, None);
        if !db_path.is_file() {
            return None;
        }
        let now_ms = jiff::Timestamp::now().as_millisecond();
        match AsyncQueryDiscovery::open(
            &db_path,
            &self.runtime_dir,
            self.discovery_budget,
            now_ms,
            self.origins.clone(),
            Arc::clone(&self.bridge),
        ) {
            Ok(discovery) => Some(Box::new(discovery)),
            Err(error) => {
                eprintln!("按查询补全不可用（不影响搜索）：{error}");
                None
            }
        }
    }

    fn verifier(&self) -> Option<Box<dyn StoppedVerifier + Send>> {
        let now_ms = jiff::Timestamp::now().as_millisecond();
        let db_path = resolve_snapshot_db(&self.data_dir, None);
        let store: Option<Box<dyn ServiceStatusStore>> = if db_path.is_file() {
            match SqliteIdentityStore::open(&db_path) {
                Ok(store) => Some(Box::new(store)),
                Err(error) => {
                    eprintln!("逐车状态缓存不可用（不影响搜索）：{error}");
                    None
                }
            }
        } else {
            None
        };
        Some(Box::new(NetworkStoppedVerifier::new(
            &self.origins,
            store,
            now_ms,
        )))
    }

    fn verifier_async(&self) -> Option<AsyncVerifierPort> {
        let now_ms = jiff::Timestamp::now().as_millisecond();
        let db_path = resolve_snapshot_db(&self.data_dir, None);
        let store: Option<Box<dyn ServiceStatusStore>> = if db_path.is_file() {
            match SqliteIdentityStore::open(&db_path) {
                Ok(store) => Some(Box::new(store)),
                Err(error) => {
                    eprintln!("逐车状态缓存不可用（不影响搜索）：{error}");
                    None
                }
            }
        } else {
            None
        };
        Some(deferred_verifier(
            &self.origins,
            store,
            Arc::clone(&self.bridge),
            now_ms,
        ))
    }
}
