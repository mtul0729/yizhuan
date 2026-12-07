//! 服务进程共享状态：本地时刻表缓存与装载互斥。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex as StdMutex;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result};
use tokio::sync::{Mutex, RwLock};
use train_host::data::{LoadedData, load_data_async};
use train_host::data_source::default_origins;
use train_host::online_consent;

use crate::account_runner::{AccountRunner, LocalAccountRunner};
use crate::online_runner::{LocalOnlineRunner, OnlineRunner};
use crate::search_ports::{LocalSearchPorts, SearchPorts, SearchSettings};
use crate::snapshot_runner::{
    AsyncSnapshotSyncRunner, LocalSnapshotSyncRunner, SERVICE_SNAPSHOT_TTL_MS,
};
use crate::update_runner::{LocalUpdateRunner, UpdateRunner};

pub const DEFAULT_PORT: u16 = 8766;
pub const DEFAULT_HOST: &str = "127.0.0.1";

#[derive(Debug, Clone)]
pub struct ServerOptions {
    pub host: String,
    pub port: u16,
    pub root: PathBuf,
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub backup_dir: PathBuf,
    pub settings_path: PathBuf,
}

fn default_root() -> PathBuf {
    if let Some(value) = std::env::var_os("TRAIN_WWW_DIR") {
        let text = value.to_string_lossy();
        if !text.trim().is_empty() {
            return PathBuf::from(text.trim());
        }
    }
    train_host::data::state_root().join("www")
}

fn default_data_dir() -> PathBuf {
    train_host::data::state_root().join("data")
}

impl ServerOptions {
    pub fn from_env() -> Result<Self> {
        let root = default_root();
        let explicit_data = std::env::var_os("TRAIN_DATA_DIR")
            .map(PathBuf::from)
            .filter(|path| !path.as_os_str().is_empty());
        let data_dir = explicit_data.unwrap_or_else(default_data_dir);
        let cache_dir = train_host::data::update_cache_dir();
        let host = std::env::var("TRAIN_WEB_HOST").unwrap_or_else(|_| DEFAULT_HOST.to_string());
        let port = std::env::var("TRAIN_WEB_PORT")
            .ok()
            .and_then(|value| value.trim().parse::<u16>().ok())
            .unwrap_or(DEFAULT_PORT);
        Ok(Self {
            host,
            port,
            root: root.clone(),
            data_dir: data_dir.clone(),
            cache_dir,
            backup_dir: data_dir.join("备份"),
            settings_path: data_dir.join("设置.ini"),
        })
    }
}

pub struct AppState {
    pub options: ServerOptions,
    pub data: RwLock<Option<Arc<LoadedData>>>,
    pub write_lock: Mutex<()>,
    pub snapshot_sync: Arc<dyn AsyncSnapshotSyncRunner>,
    pub snapshot_sync_busy: AtomicBool,
    pub snapshot_write: bool,
    pub update: Arc<dyn UpdateRunner>,
    pub online: Arc<dyn OnlineRunner>,
    pub account: Arc<dyn AccountRunner>,
    pub search_ports: Arc<dyn SearchPorts>,
    pub search_settings: SearchSettings,
    pub sync_failures: Arc<StdMutex<HashMap<String, i64>>>,
    /// 在线查询开关；启动时读取本机同意状态，设置页修改后立即生效。
    online_enabled: AtomicBool,
}

impl AppState {
    /// 用全部本地执行器装配服务状态。
    pub fn new(options: ServerOptions) -> Result<Self> {
        Self::builder(options).build()
    }

    /// 测试或嵌入方按需替换执行器；未设置的项沿用本地实现。
    pub fn builder(options: ServerOptions) -> AppStateBuilder {
        AppStateBuilder {
            options,
            snapshot: None,
            update: None,
            online: None,
            account: None,
            search_ports: None,
            search_settings: None,
            snapshot_write: None,
            online_enabled: None,
        }
    }
}

pub struct AppStateBuilder {
    options: ServerOptions,
    snapshot: Option<Arc<dyn AsyncSnapshotSyncRunner>>,
    update: Option<Arc<dyn UpdateRunner>>,
    online: Option<Arc<dyn OnlineRunner>>,
    account: Option<Arc<dyn AccountRunner>>,
    search_ports: Option<Arc<dyn SearchPorts>>,
    search_settings: Option<SearchSettings>,
    snapshot_write: Option<bool>,
    online_enabled: Option<bool>,
}

impl AppStateBuilder {
    pub fn snapshot(mut self, runner: Arc<dyn AsyncSnapshotSyncRunner>) -> Self {
        self.snapshot = Some(runner);
        self
    }

    pub fn update(mut self, runner: Arc<dyn UpdateRunner>) -> Self {
        self.update = Some(runner);
        self
    }

    pub fn online(mut self, runner: Arc<dyn OnlineRunner>) -> Self {
        self.online = Some(runner);
        self
    }

    pub fn account(mut self, runner: Arc<dyn AccountRunner>) -> Self {
        self.account = Some(runner);
        self
    }

    pub fn search_ports(mut self, ports: Arc<dyn SearchPorts>) -> Self {
        self.search_ports = Some(ports);
        self
    }

    pub fn search_settings(mut self, settings: SearchSettings) -> Self {
        self.search_settings = Some(settings);
        self
    }

    /// 覆盖显式快照同步开关；默认读 `TRAIN_SNAPSHOT_WRITE`。
    pub fn snapshot_write(mut self, enabled: bool) -> Self {
        self.snapshot_write = Some(enabled);
        self
    }

    /// 覆盖在线查询开关；默认读取本机同意状态，未开启时为 `false`。
    pub fn online_enabled(mut self, enabled: bool) -> Self {
        self.online_enabled = Some(enabled);
        self
    }

    pub fn build(self) -> Result<AppState> {
        let options = self.options;
        let origins = default_origins();
        let online_enabled = self
            .online_enabled
            .unwrap_or_else(|| online_consent::is_enabled_sync(&options.data_dir));
        let search_settings = self
            .search_settings
            .unwrap_or_else(SearchSettings::from_env);
        let snapshot = self.snapshot.unwrap_or_else(|| {
            Arc::new(LocalSnapshotSyncRunner::new(
                options.data_dir.clone(),
                options.cache_dir.clone(),
                SERVICE_SNAPSHOT_TTL_MS,
                origins.clone(),
                Arc::new(crate::blocking::ServiceBlockingBridge),
            ))
        });
        let update = self.update.unwrap_or_else(|| {
            Arc::new(LocalUpdateRunner::new(
                options.data_dir.clone(),
                options.cache_dir.clone(),
                Arc::new(crate::blocking::ServiceBlockingBridge),
            ))
        });
        let online = self.online.unwrap_or_else(|| {
            Arc::new(LocalOnlineRunner::new(&options.data_dir, origins.clone()))
        });
        let account = self.account.unwrap_or_else(|| {
            Arc::new(LocalAccountRunner::new(&options.data_dir, origins.clone()))
        });
        let search_ports = self.search_ports.unwrap_or_else(|| {
            Arc::new(LocalSearchPorts::new(
                &options.data_dir,
                &options.cache_dir,
                search_settings.discover_missing,
                search_settings.discovery_budget,
                origins,
            ))
        });
        std::fs::create_dir_all(&options.data_dir)
            .with_context(|| format!("创建数据目录失败：{}", options.data_dir.display()))?;
        std::fs::create_dir_all(&options.cache_dir)
            .with_context(|| format!("创建缓存目录失败：{}", options.cache_dir.display()))?;
        std::fs::create_dir_all(options.cache_dir.join("runtime")).with_context(|| {
            format!(
                "创建缓存运行目录失败：{}",
                options.cache_dir.join("runtime").display()
            )
        })?;
        std::fs::create_dir_all(&options.backup_dir)
            .with_context(|| format!("创建备份目录失败：{}", options.backup_dir.display()))?;
        Ok(AppState {
            options,
            data: RwLock::new(None),
            write_lock: Mutex::new(()),
            snapshot_sync: snapshot,
            snapshot_sync_busy: AtomicBool::new(false),
            snapshot_write: self.snapshot_write.unwrap_or_else(snapshot_write_enabled),
            update,
            online,
            account,
            search_ports,
            search_settings,
            sync_failures: Arc::new(StdMutex::new(HashMap::new())),
            online_enabled: AtomicBool::new(online_enabled),
        })
    }
}

impl AppState {
    pub fn online_active(&self) -> bool {
        self.online_enabled.load(Ordering::Relaxed)
    }

    pub fn set_online_active(&self, enabled: bool) {
        self.online_enabled.store(enabled, Ordering::Relaxed);
    }

    /// 读取缓存；未初始化时在 blocking 池中装载。
    pub async fn ensure_data(&self) -> Result<Arc<LoadedData>> {
        if let Some(data) = self.data.read().await.as_ref() {
            return Ok(data.clone());
        }
        let _write = self.write_lock.lock().await;
        if let Some(data) = self.data.read().await.as_ref() {
            return Ok(data.clone());
        }
        let loaded = load_data_async(&self.options.data_dir).await?;
        let loaded = Arc::new(loaded);
        *self.data.write().await = Some(loaded.clone());
        Ok(loaded)
    }

    /// 强制重载本地文件；装载完成前继续返回旧数据。
    pub async fn reload(&self) -> Result<Arc<LoadedData>> {
        let _write = self.write_lock.lock().await;
        self.reload_locked().await
    }

    /// 已持有写锁时重载，避免与一键更新同一路径重复加锁。
    pub(crate) async fn reload_locked(&self) -> Result<Arc<LoadedData>> {
        let loaded = load_data_async(&self.options.data_dir).await?;
        let loaded = Arc::new(loaded);
        *self.data.write().await = Some(loaded.clone());
        Ok(loaded)
    }
}

fn snapshot_write_enabled() -> bool {
    std::env::var("TRAIN_SNAPSHOT_WRITE")
        .map(|value| value != "0")
        .unwrap_or(true)
}
