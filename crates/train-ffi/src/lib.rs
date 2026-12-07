//! Rust 核心的 UniFFI 边界：Android 等平台外壳直接调用，不经过本地 HTTP 服务。
//!
//! 这里只做参数编排与 JSON 序列化，搜索与快照读取全部复用 `train-core` /
//! `train-host`；字段命名与现有 `/api/*` 响应保持一致。

mod online;
mod snapshots;

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use train_core::{
    DESKTOP_PROFILE, MOBILE_PROFILE, SearchExtras, SearchMode as CoreSearchMode, SearchRequest,
    is_iso_date, normalize_station_name, search_product, search_product_set,
};
use train_host::data::{
    TIMETABLE_FILE, data_dir_usable, filter_city_index, load_city_index, load_data,
};
use train_host::data_source::{self, PreferredUpdate};
use train_host::lulutong_update::AsyncNetworkBridge;
use train_host::manifest::read_timetable_header_blocking;
use train_host::online_consent;
use train_host::package_update::{
    import_package_zip_with_log, inspect_package_zip, install_package_source_async,
};
use train_host::search_run::{SearchRunRequest, StationPolicy, run as run_search};
use train_host::service_status::{NetworkStoppedVerifier, ServiceStatusStore};
use train_host::snapshots::{
    ImportOptions, SqliteIdentityStore, import_package as import_data_package, open_snapshots_db,
};
use train_host::update_runner::{LocalUpdateRunner, UpdateRequest, UpdateRunner};

uniffi::setup_scaffolding!("train_ffi");

/// Android 上必须在第一次 TLS 校验前把 JVM 环境交给平台证书校验器。
#[cfg(target_os = "android")]
#[jni::jni_mangle("com.yizhuan.mobile.TlsInit", "init", "(Landroid/content/Context;)V")]
pub fn init_android_tls<'caller>(
    mut env: jni::EnvUnowned<'caller>,
    _class: jni::objects::JClass<'caller>,
    context: jni::objects::JObject<'caller>,
) {
    use jni::errors::ThrowRuntimeExAndDefault;

    env.with_env(|env| rustls_platform_verifier::android::init_with_env(env, context))
        .resolve::<ThrowRuntimeExAndDefault>();
}

/// FFI 调用失败；消息直接来自核心校验或数据装载错误。
#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum FfiError {
    #[error("{message}")]
    Failure { message: String },
}

impl FfiError {
    fn new(message: impl Into<String>) -> Self {
        Self::Failure {
            message: message.into(),
        }
    }

    fn message(&self) -> &str {
        match self {
            Self::Failure { message } => message,
        }
    }
}

fn failure(error: impl std::fmt::Display) -> FfiError {
    FfiError::new(error.to_string())
}

fn failure_chain(error: anyhow::Error) -> FfiError {
    FfiError::new(format!("{error:#}"))
}

/// 记录一次 FFI 调用的方法名、耗时和最终错误。
fn timed<T>(method: &str, action: impl FnOnce() -> Result<T, FfiError>) -> Result<T, FfiError> {
    let started = Instant::now();
    let result = action();
    let elapsed = started.elapsed().as_millis();
    match &result {
        Ok(_) => log::debug!("{method}: ok in {elapsed} ms"),
        Err(error) => log::warn!("{method}: failed in {elapsed} ms: {}", error.message()),
    }
    result
}

/// Android 的 stdout/stderr 默认不进入 logcat，这里把 `log` 接到系统日志。
#[cfg(target_os = "android")]
fn init_logging() {
    use std::sync::Once;

    static INIT: Once = Once::new();
    INIT.call_once(|| {
        let level = android_log_level();
        android_logger::init_once(
            android_logger::Config::default()
                .with_tag("yizhuan")
                .with_max_level(level),
        );
        log_panics::init();
        log::debug!("rust logging initialized at {level}");
    });
}

#[cfg(not(target_os = "android"))]
fn init_logging() {}

/// debug 构建默认 Debug，release 默认 Info；`log.tag.yizhuan` 可临时提级。
#[cfg(target_os = "android")]
fn android_log_level() -> log::LevelFilter {
    android_property("log.tag.yizhuan")
        .and_then(|value| parse_log_level(&value))
        .unwrap_or(if cfg!(debug_assertions) {
            log::LevelFilter::Debug
        } else {
            log::LevelFilter::Info
        })
}

#[cfg(target_os = "android")]
fn android_property(name: &str) -> Option<String> {
    use std::ffi::{CStr, CString};
    use std::os::raw::{c_char, c_int};

    unsafe extern "C" {
        fn __system_property_get(name: *const c_char, value: *mut c_char) -> c_int;
    }

    let name = CString::new(name).ok()?;
    let mut value = [0 as c_char; 92];
    let len = unsafe { __system_property_get(name.as_ptr(), value.as_mut_ptr()) };
    if len <= 0 {
        return None;
    }
    Some(
        unsafe { CStr::from_ptr(value.as_ptr()) }
            .to_string_lossy()
            .into_owned(),
    )
}

#[cfg(target_os = "android")]
fn parse_log_level(value: &str) -> Option<log::LevelFilter> {
    match value.trim().to_ascii_lowercase().as_str() {
        "verbose" | "trace" => Some(log::LevelFilter::Trace),
        "debug" => Some(log::LevelFilter::Debug),
        "info" => Some(log::LevelFilter::Info),
        "warn" => Some(log::LevelFilter::Warn),
        "error" => Some(log::LevelFilter::Error),
        "off" | "silent" => Some(log::LevelFilter::Off),
        _ => None,
    }
}

/// 搜索模式；Kotlin 侧得到 `SearchMode` 枚举，不再传字符串。
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SearchMode {
    Normal,
    Multi,
    Split,
}

impl From<SearchMode> for CoreSearchMode {
    fn from(mode: SearchMode) -> Self {
        match mode {
            SearchMode::Normal => CoreSearchMode::Normal,
            SearchMode::Multi => CoreSearchMode::Multi,
            SearchMode::Split => CoreSearchMode::Split,
        }
    }
}

/// 离线搜索请求；只把调用级参数类型化，可选搜索参数仍用 `options_json`。
#[derive(Debug, Clone, uniffi::Record)]
pub struct SearchInput {
    pub from: String,
    pub to: String,
    pub options_json: String,
    pub travel_date: String,
    pub mode: SearchMode,
    pub slack: i32,
    pub mobile: bool,
    /// 出发侧候选名称；首个名称同时作为 `from` 的展示名。
    pub origin_candidates: Option<Vec<String>>,
    /// 目的侧候选名称；首个名称同时作为 `to` 的展示名。
    pub destination_candidates: Option<Vec<String>>,
}

/// 绑定到某个数据目录的核心客户端。
#[derive(uniffi::Object)]
pub struct TrainFfi {
    data_dir: PathBuf,
    progress: Arc<Mutex<String>>,
    station_index: Arc<Mutex<Option<Arc<StationSuggestionIndex>>>>,
}

#[derive(Clone)]
struct StationSuggestionIndex {
    stations: Vec<String>,
    cities: BTreeMap<String, Vec<String>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StationSuggestion {
    name: String,
    kind: &'static str,
    station_count: usize,
    stations: Vec<String>,
}

struct RankedSuggestion {
    rank: u8,
    kind_rank: u8,
    suggestion: StationSuggestion,
}

#[uniffi::export]
impl TrainFfi {
    #[uniffi::constructor]
    pub fn new(data_dir: String) -> Arc<Self> {
        init_logging();
        Arc::new(Self {
            data_dir: data_dir.into(),
            progress: Arc::new(Mutex::new(String::new())),
            station_index: Arc::new(Mutex::new(None)),
        })
    }

    /// 产品搜索；返回与 `POST /api/search` 相同的 `SearchOutcome` JSON。
    ///
    /// `options_json` 是搜索参数对象，`mode` 为 `normal` / `multi` / `split`；
    /// `mobile` 选择移动端性能档位。在线停运核验只在用户显式开启在线查询后
    /// 才启用；FFI 不做快照自动同步。
    pub fn search(&self, input: SearchInput) -> Result<String, FfiError> {
        timed("search", || search(&self.data_dir, input))
    }

    /// 读取闭区间内的快照；返回与 `GET /api/snapshots/window` 相同的 JSON。
    pub fn snapshot_window(&self, from: String, to: String) -> Result<String, FfiError> {
        snapshots::window(&self.data_dir, &from, &to)
    }

    /// 读取离参考日期最近的快照；返回与 `GET /api/snapshots/nearest` 相同的 JSON。
    pub fn nearest_snapshot(&self, date: String) -> Result<String, FfiError> {
        snapshots::nearest(&self.data_dir, &date)
    }

    /// 返回本机数据目录是否已有可搜索的时刻表，以及数据版本信息。
    pub fn data_status(&self) -> Result<String, FfiError> {
        data_status(&self.data_dir)
    }

    /// 主动查询单段余票、票价与正晚点；返回与 `GET /api/online/train` 相同的 JSON。
    ///
    /// 只有用户在设置里显式开启在线查询后才联网；未开启时直接返回错误，
    /// 不发起任何请求，也不影响离线搜索。
    pub fn query_online(
        &self,
        train: String,
        date: String,
        from: String,
        to: String,
    ) -> Result<String, FfiError> {
        timed("online", || {
            online_consent::ensure_enabled_sync(&self.data_dir).map_err(FfiError::new)?;
            online::query(&self.data_dir, &train, &date, &from, &to)
        })
    }

    /// 单段在线查询，`timeoutMs` 限制从发起到返回的总等待时间。
    pub fn query_online_with_timeout(
        &self,
        train: String,
        date: String,
        from: String,
        to: String,
        timeout_ms: u32,
    ) -> Result<String, FfiError> {
        timed("online", || {
            online_consent::ensure_enabled_sync(&self.data_dir).map_err(FfiError::new)?;
            online::query_with_timeout(
                &self.data_dir,
                &train,
                &date,
                &from,
                &to,
                timeout_ms,
            )
        })
    }

    /// 查询单趟车在乘车日是否开行；返回 `{"status":"running|stopped|unknown"}`。
    ///
    /// 用于结果页在逐段核验余票后剔除 12306 已确认当日不开行的方案。
    /// 只有用户显式开启在线查询后才联网；超时或网络失败返回 `unknown`。
    pub fn train_run_status(
        &self,
        train: String,
        date: String,
        timeout_ms: u32,
    ) -> Result<String, FfiError> {
        timed("run-status", || {
            online_consent::ensure_enabled_sync(&self.data_dir).map_err(FfiError::new)?;
            online::train_run_status(&self.data_dir, &train, &date, timeout_ms)
        })
    }

    /// 返回在线查询开关状态；默认关闭。
    pub fn online_consent_status(&self) -> Result<String, FfiError> {
        online_consent_status(&self.data_dir)
    }

    /// 显式开启或关闭在线查询；开启时记录同意版本与时间。
    pub fn set_online_consent(&self, enabled: bool) -> Result<String, FfiError> {
        let runtime = runtime()?;
        runtime
            .block_on(online_consent::set_enabled(&self.data_dir, enabled))
            .map_err(FfiError::new)?;
        online_consent_status(&self.data_dir)
    }

    /// 按站名或城市名联想；最多返回 8 条，城市会带出已知站点。
    pub fn suggest_stations(&self, query: String, limit: i32) -> Result<String, FfiError> {
        timed("suggest-stations", || {
            let query = normalize_station_name(&query).to_lowercase();
            if query.is_empty() || limit <= 0 {
                return Ok("[]".to_string());
            }
            let index = self.station_index()?;
            let mut ranked = Vec::new();
            for (city, stations) in &index.cities {
                let Some(rank) = match_rank(city, &query) else {
                    continue;
                };
                ranked.push(RankedSuggestion {
                    rank,
                    kind_rank: 0,
                    suggestion: StationSuggestion {
                        name: city.clone(),
                        kind: "city",
                        station_count: stations.len(),
                        stations: stations.clone(),
                    },
                });
            }
            for station in &index.stations {
                let Some(rank) = match_rank(station, &query) else {
                    continue;
                };
                ranked.push(RankedSuggestion {
                    rank,
                    kind_rank: 1,
                    suggestion: StationSuggestion {
                        name: station.clone(),
                        kind: "station",
                        station_count: 1,
                        stations: vec![station.clone()],
                    },
                });
            }
            ranked.sort_by(|left, right| {
                left.rank
                    .cmp(&right.rank)
                    .then(left.kind_rank.cmp(&right.kind_rank))
                    .then(
                        left.suggestion
                            .name
                            .chars()
                            .count()
                            .cmp(&right.suggestion.name.chars().count()),
                    )
                    .then(left.suggestion.name.cmp(&right.suggestion.name))
            });
            let limit = limit.clamp(1, 8) as usize;
            let output: Vec<StationSuggestion> = ranked
                .into_iter()
                .take(limit)
                .map(|ranked| ranked.suggestion)
                .collect();
            serde_json::to_string(&output).map_err(failure)
        })
    }

    /// 返回最近一次数据操作的阶段文本，供外壳在忙碌时轮询显示。
    pub fn last_progress(&self) -> String {
        self.progress
            .lock()
            .map(|line| line.clone())
            .unwrap_or_default()
    }

    /// 导入朋友分享的完整数据包目录；成功后整体替换本机数据目录。
    pub fn import_package(&self, source: String) -> Result<String, FfiError> {
        timed("import-package", || {
            let started = Instant::now();
            self.set_progress("正在校验并导入数据包目录 ...");
            let runtime = runtime()?;
            let summary = runtime
                .block_on(import_data_package(
                    Path::new(&source),
                    &self.data_dir,
                    ImportOptions { force: true },
                ))
                .map_err(failure_chain)?;
            self.record_import(&summary, false);
            self.invalidate_station_index();
            self.set_progress(format!(
                "已导入数据包：服务日 {}，数据版本 {}",
                summary.manifest.service_date, summary.manifest.data_version
            ));
            log::info!(
                "import-package: service date {}, version {}, {} base files, {} ms",
                summary.manifest.service_date,
                summary.manifest.data_version,
                summary.base_files,
                started.elapsed().as_millis()
            );
            Ok(serde_json::json!({
                "bundleId": summary.manifest.bundle_id,
                "serviceDate": summary.manifest.service_date,
                "dataVersion": summary.manifest.data_version,
                "baseFiles": summary.base_files,
            })
            .to_string())
        })
    }

    /// 读取 zip 数据包清单，供导入前确认服务日与版本；不修改本机数据。
    pub fn inspect_package_zip(&self, path: String) -> Result<String, FfiError> {
        let runtime = runtime()?;
        let manifest = runtime
            .block_on(inspect_package_zip(Path::new(&path), &self.cache_root()))
            .map_err(FfiError::new)?;
        Ok(serde_json::json!({
            "bundleId": manifest.bundle_id,
            "serviceDate": manifest.service_date,
            "dataVersion": manifest.data_version,
        })
        .to_string())
    }

    /// 导入本地 zip 数据包；成功后整体替换本机数据目录。
    pub fn import_package_zip(&self, path: String) -> Result<String, FfiError> {
        timed("import-package-zip", || {
            let started = Instant::now();
            let runtime = runtime()?;
            let progress = self.progress.clone();
            let summary = runtime
                .block_on(import_package_zip_with_log(
                    Path::new(&path),
                    &self.cache_root(),
                    &self.data_dir,
                    &|line| {
                        log::debug!("import-package-zip progress: {line}");
                        if let Ok(mut current) = progress.lock() {
                            *current = line.to_string();
                        }
                    },
                ))
                .map_err(FfiError::new)?;
            self.record_import(&summary, false);
            self.invalidate_station_index();
            self.set_progress(format!(
                "已导入数据包：服务日 {}，数据版本 {}",
                summary.manifest.service_date, summary.manifest.data_version
            ));
            log::info!(
                "import-package-zip: service date {}, version {}, {} base files, {} ms",
                summary.manifest.service_date,
                summary.manifest.data_version,
                summary.base_files,
                started.elapsed().as_millis()
            );
            Ok(serde_json::json!({
                "bundleId": summary.manifest.bundle_id,
                "serviceDate": summary.manifest.service_date,
                "dataVersion": summary.manifest.data_version,
                "baseFiles": summary.base_files,
            })
            .to_string())
        })
    }

    /// 返回本机数据源设置；地址只展示协议与主机，避免泄露路径中的 token。
    pub fn data_source_status(&self) -> Result<String, FfiError> {
        data_source_status(&self.data_dir)
    }

    /// 校验数据源但不保存、不导入；返回将要导入的来源主机和摘要。
    pub fn preview_data_source(&self, input: String, is_text: bool) -> Result<String, FfiError> {
        let runtime = runtime()?;
        let input = input.trim();
        let config = if is_text {
            data_source::parse_source_document(input).map_err(FfiError::new)?
        } else {
            runtime
                .block_on(data_source::resolve_url_async(&AsyncNetworkBridge, input))
                .map_err(|error| FfiError::new(format!("地址校验失败：{error}")))?
        };
        Ok(serde_json::json!({
            "hosts": config.hosts(),
            "summary": config.summary(),
            "capabilities": config.capabilities(),
        })
        .to_string())
    }

    /// 校验并保存用户填写的数据源地址；保存动作会显式联网读取 `source.json`。
    pub fn set_data_source(&self, url: String) -> Result<String, FfiError> {
        let runtime = runtime()?;
        let url = url.trim();
        let config = runtime
            .block_on(data_source::resolve_url_async(&AsyncNetworkBridge, url))
            .map_err(FfiError::new)?;
        let path = data_source::path_for_data_dir(&self.data_dir);
        runtime
            .block_on(data_source::save_config_async(&path, url, &config))
            .map_err(FfiError::new)?;
        data_source_status(&self.data_dir)
    }

    /// 校验并保存用户直接粘贴的 `source.json` 内容，不访问网络。
    pub fn set_data_source_text(&self, text: String) -> Result<String, FfiError> {
        let runtime = runtime()?;
        let config = data_source::parse_source_document(text.trim()).map_err(FfiError::new)?;
        let path = data_source::path_for_data_dir(&self.data_dir);
        runtime
            .block_on(data_source::save_inline_async(&path, &config))
            .map_err(FfiError::new)?;
        data_source_status(&self.data_dir)
    }

    /// 一次完成地址校验、保存和首次导入。
    ///
    /// `import_now` 为 `true` 时校验成功后立即按已保存配置更新数据；失败不会回滚
    /// 已保存的设置，错误消息带阶段前缀，调用方据此保留输入并提示重试。
    pub fn connect_data_source(&self, url: String, import_now: bool) -> Result<String, FfiError> {
        timed("connect-data-source", || {
            let runtime = runtime()?;
            let url = url.trim();
            self.set_progress("正在校验数据源地址 ...");
            let config = runtime
                .block_on(data_source::resolve_url_async(&AsyncNetworkBridge, url))
                .map_err(|error| FfiError::new(format!("地址校验失败：{error}")))?;
            let path = data_source::path_for_data_dir(&self.data_dir);
            self.set_progress("正在保存数据源 ...");
            runtime
                .block_on(data_source::save_config_async(&path, url, &config))
                .map_err(|error| FfiError::new(format!("保存数据源失败：{error}")))?;
            let loaded = data_source::LoadedDataSource {
                origin: data_source::SourceOrigin::File,
                url: Some(url.to_string()),
                config,
            };
            self.finish_connect(&runtime, loaded, import_now)
        })
    }

    /// 一次完成粘贴内容校验、保存和首次导入，不读取远端 `source.json`。
    pub fn connect_data_source_text(
        &self,
        text: String,
        import_now: bool,
    ) -> Result<String, FfiError> {
        timed("connect-data-source-text", || {
            let runtime = runtime()?;
            self.set_progress("正在校验数据源内容 ...");
            let config = data_source::parse_source_document(text.trim()).map_err(FfiError::new)?;
            let path = data_source::path_for_data_dir(&self.data_dir);
            self.set_progress("正在保存数据源 ...");
            runtime
                .block_on(data_source::save_inline_async(&path, &config))
                .map_err(|error| FfiError::new(format!("保存数据源失败：{error}")))?;
            let loaded = data_source::LoadedDataSource {
                origin: data_source::SourceOrigin::File,
                url: None,
                config,
            };
            self.finish_connect(&runtime, loaded, import_now)
        })
    }

    /// 清除本机数据源设置；已导入的数据不受影响。
    pub fn clear_data_source(&self) -> Result<String, FfiError> {
        let runtime = runtime()?;
        let path = data_source::path_for_data_dir(&self.data_dir);
        runtime
            .block_on(data_source::clear_file(&path))
            .map_err(FfiError::new)?;
        data_source_status(&self.data_dir)
    }

    /// 按已保存的数据源显式更新；增量来源与完整数据包都支持。
    pub fn update_from_source(&self) -> Result<String, FfiError> {
        timed("update-from-source", || {
            let runtime = runtime()?;
            self.set_progress("正在读取数据源设置 ...");
            let loaded = runtime
                .block_on(data_source::resolve_async(
                    &AsyncNetworkBridge,
                    &self.data_dir,
                ))
                .map_err(FfiError::new)?;
            Ok(self.update_with_loaded(&runtime, &loaded)?.to_string())
        })
    }
}

impl TrainFfi {
    fn finish_connect(
        &self,
        runtime: &tokio::runtime::Runtime,
        loaded: data_source::LoadedDataSource,
        import_now: bool,
    ) -> Result<String, FfiError> {
        if !import_now {
            self.set_progress("数据源已保存");
            let status = data_source_status(&self.data_dir)?;
            let mut output = match serde_json::from_str::<serde_json::Value>(&status) {
                Ok(serde_json::Value::Object(map)) => map,
                _ => serde_json::Map::new(),
            };
            output.insert("connected".to_string(), serde_json::Value::Bool(true));
            output.insert("imported".to_string(), serde_json::Value::Bool(false));
            return Ok(serde_json::Value::Object(output).to_string());
        }
        let mut output = self
            .update_with_loaded(runtime, &loaded)
            .map_err(|error| FfiError::new(format!("导入失败：{error}")))?;
        if let serde_json::Value::Object(map) = &mut output {
            map.insert("connected".to_string(), serde_json::Value::Bool(true));
            map.insert("imported".to_string(), serde_json::Value::Bool(true));
        }
        Ok(output.to_string())
    }

    fn invalidate_station_index(&self) {
        if let Ok(mut cache) = self.station_index.lock() {
            *cache = None;
        }
    }

    fn station_index(&self) -> Result<Arc<StationSuggestionIndex>, FfiError> {
        if let Ok(cache) = self.station_index.lock()
            && let Some(index) = cache.as_ref()
        {
            return Ok(index.clone());
        }
        let index = Arc::new(load_station_index(
            &self.data_dir,
            &station_cache_root(&self.data_dir),
        )?);
        if let Ok(mut cache) = self.station_index.lock() {
            *cache = Some(index.clone());
        }
        Ok(index)
    }

    fn cache_root(&self) -> PathBuf {
        self.data_dir
            .parent()
            .unwrap_or(&self.data_dir)
            .join("cache")
    }

    fn set_progress(&self, message: impl Into<String>) {
        if let Ok(mut current) = self.progress.lock() {
            *current = message.into();
        }
    }

    fn progress_sink(&self) -> Arc<dyn Fn(&str) + Send + Sync> {
        let progress = self.progress.clone();
        Arc::new(move |line: &str| {
            if let Ok(mut current) = progress.lock() {
                *current = line.to_string();
            }
        })
    }

    fn record_import(&self, summary: &train_host::snapshots::PackageImportSummary, checked: bool) {
        let file_count = summary.manifest.tables.len() as u64 + summary.base_files as u64;
        let mut status = read_install_status(&self.data_dir);
        status.bundle_id = summary.manifest.bundle_id.clone();
        status.service_date = summary.manifest.service_date.clone();
        status.data_version = summary.manifest.data_version.clone();
        status.file_count = file_count;
        let now = timestamp_now();
        status.imported_at = now.clone();
        if checked {
            status.last_checked_at = now;
        }
        let _ = write_install_status(&self.data_dir, &status);
    }

    fn record_checked(&self, service_date: &str, data_version: &str) {
        let mut status = read_install_status(&self.data_dir);
        status.service_date = service_date.to_string();
        status.data_version = data_version.to_string();
        if status.file_count == 0 {
            status.file_count = count_data_files(&self.data_dir);
        }
        status.last_checked_at = timestamp_now();
        let _ = write_install_status(&self.data_dir, &status);
    }

    fn update_with_loaded(
        &self,
        runtime: &tokio::runtime::Runtime,
        loaded: &data_source::LoadedDataSource,
    ) -> Result<serde_json::Value, FfiError> {
        let cache_root = self.cache_root();
        match loaded.config.preferred_update() {
            Some(PreferredUpdate::Lulutong(_)) => {
                std::fs::create_dir_all(&self.data_dir).map_err(failure)?;
                self.set_progress("正在检查数据源 ...");
                let runner = LocalUpdateRunner::with_tokio_pool(self.data_dir.clone(), cache_root)
                    .with_progress(self.progress_sink());
                let report = runtime
                    .block_on(runner.update(&UpdateRequest {
                        service_date: jiff::ZonedDateTime::now().date().to_string(),
                        include_temp: false,
                        add_stations: true,
                        now_ms: jiff::Timestamp::now().as_millisecond(),
                    }))
                    .map_err(FfiError::new)?;
                if !report.outcome.success {
                    self.set_progress(format!("更新失败：{}", report.outcome.message));
                    return Err(FfiError::new(report.outcome.message));
                }
                self.invalidate_station_index();
                self.record_checked(&report.outcome.service_date, &report.outcome.version);
                self.set_progress(format!(
                    "更新完成：服务日 {}，数据版本 {}",
                    report.outcome.service_date, report.outcome.version
                ));
                Ok(serde_json::json!({
                    "updated": true,
                    "serviceDate": report.outcome.service_date,
                    "dataVersion": report.outcome.version,
                    "trainCount": report.outcome.train_count,
                }))
            }
            Some(PreferredUpdate::Package(package)) => {
                self.set_progress("正在下载完整数据包 ...");
                let summary = runtime
                    .block_on(install_package_source_async(
                        &AsyncNetworkBridge,
                        &cache_root,
                        &self.data_dir,
                        package,
                        &|line| self.set_progress(line),
                    ))
                    .map_err(FfiError::new)?;
                self.record_import(&summary, true);
                self.invalidate_station_index();
                self.set_progress(format!(
                    "更新完成：服务日 {}，数据版本 {}",
                    summary.manifest.service_date, summary.manifest.data_version
                ));
                Ok(serde_json::json!({
                    "updated": true,
                    "bundleId": summary.manifest.bundle_id,
                    "serviceDate": summary.manifest.service_date,
                    "dataVersion": summary.manifest.data_version,
                    "baseFiles": summary.base_files,
                }))
            }
            None => Err(FfiError::new("数据源没有可用的更新来源")),
        }
    }
}

fn runtime() -> Result<tokio::runtime::Runtime, FfiError> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(failure)
}

fn data_source_status(data_dir: &Path) -> Result<String, FfiError> {
    let runtime = runtime()?;
    let status = runtime
        .block_on(data_source::status(data_dir))
        .map_err(FfiError::new)?;
    Ok(serde_json::json!({
        "configured": status.configured,
        "origin": status.origin,
        "url": status.url.as_deref().map(data_source::redact_url),
        "capabilities": status.capabilities,
        "summary": status.summary,
        "hosts": status.hosts,
        "path": status.path,
    })
    .to_string())
}

fn online_consent_status(data_dir: &Path) -> Result<String, FfiError> {
    let consent = online_consent::load_sync(data_dir).map_err(FfiError::new)?;
    Ok(serde_json::json!({
        "enabled": consent.active(),
        "consentVersion": consent.consent_version,
        "consentedAt": consent.consented_at,
        "currentVersion": online_consent::CURRENT_CONSENT_VERSION,
        "message": online_consent::CONSENT_REQUIRED_MESSAGE,
    })
    .to_string())
}

fn data_status(data_dir: &Path) -> Result<String, FfiError> {
    let timetable = data_dir.join(TIMETABLE_FILE);
    let ready = timetable.is_file();
    let header = if ready {
        read_timetable_header_blocking(data_dir).unwrap_or_default()
    } else {
        Default::default()
    };
    let mut install = read_install_status(data_dir);
    if header.service_date.is_empty() {
        // 兼容尚未写入安装状态的老数据目录。
    } else {
        install.service_date = header.service_date.clone();
        install.data_version = header.data_version.clone();
    }
    if install.file_count == 0 && ready {
        install.file_count = count_data_files(data_dir);
    }
    Ok(serde_json::json!({
        "ready": ready,
        "path": data_dir.display().to_string(),
        "serviceDate": install.service_date,
        "dataVersion": install.data_version,
        "bundleId": install.bundle_id,
        "fileCount": install.file_count,
        "importedAt": install.imported_at,
        "lastCheckedAt": install.last_checked_at,
    })
    .to_string())
}

fn load_station_index(
    data_dir: &Path,
    cache_dir: &Path,
) -> Result<StationSuggestionIndex, FfiError> {
    if !data_dir_usable(data_dir) {
        return Err(FfiError::new("数据尚未就绪，请先导入数据包"));
    }
    let data = load_data(data_dir).map_err(failure)?;
    let stations: Vec<String> = data
        .timetable
        .display_station_names()
        .map(str::to_string)
        .collect();
    let known: HashSet<String> = stations.iter().cloned().collect();
    let cities = filter_city_index(load_city_index(cache_dir), &known);
    Ok(StationSuggestionIndex { stations, cities })
}

/// 城市索引来自路路通运行态缓存。新目录与 `data/` 同级，旧数据目录则把
/// `数据缓存/` 放在 `data/` 内；读取时兼容两种布局，写盘仍使用标准缓存。
fn station_cache_root(data_dir: &Path) -> PathBuf {
    let standard = data_dir.parent().unwrap_or(data_dir).join("cache");
    if standard.join("runtime").join("station_name.js").is_file() {
        return standard;
    }
    let legacy = data_dir.join("数据缓存");
    if legacy.join("runtime").join("station_name.js").is_file() {
        return legacy;
    }
    standard
}

fn match_rank(name: &str, query: &str) -> Option<u8> {
    let name = name.to_lowercase();
    if name == query {
        Some(0)
    } else if name.starts_with(query) {
        Some(1)
    } else if name.contains(query) {
        Some(2)
    } else {
        None
    }
}

const INSTALL_STATUS_FILE: &str = "install-status.json";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct InstallStatus {
    bundle_id: String,
    service_date: String,
    data_version: String,
    file_count: u64,
    imported_at: String,
    last_checked_at: String,
}

fn read_install_status(data_dir: &Path) -> InstallStatus {
    std::fs::read_to_string(data_dir.join(INSTALL_STATUS_FILE))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn write_install_status(data_dir: &Path, status: &InstallStatus) -> Result<(), FfiError> {
    std::fs::create_dir_all(data_dir).map_err(failure)?;
    let path = data_dir.join(INSTALL_STATUS_FILE);
    let temp = data_dir.join(format!("{INSTALL_STATUS_FILE}.tmp"));
    let text = serde_json::to_vec_pretty(status).map_err(failure)?;
    std::fs::write(&temp, text).map_err(failure)?;
    std::fs::rename(&temp, &path).map_err(failure)
}

fn timestamp_now() -> String {
    jiff::ZonedDateTime::now()
        .strftime("%Y-%m-%d %H:%M:%S")
        .to_string()
}

fn count_data_files(data_dir: &Path) -> u64 {
    fn walk(dir: &Path, count: &mut u64) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.file_name().and_then(|name| name.to_str()) == Some(INSTALL_STATUS_FILE) {
                continue;
            }
            if path.is_dir() {
                walk(&path, count);
            } else if path.is_file() {
                *count += 1;
            }
        }
    }
    let mut count = 0;
    walk(data_dir, &mut count);
    count
}

fn search(data_dir: &Path, input: SearchInput) -> Result<String, FfiError> {
    let started = Instant::now();
    let from = input.from.trim();
    let to = input.to.trim();
    if from.is_empty() || to.is_empty() {
        return Err(FfiError::new("出发站与目的站不能为空"));
    }
    let travel_date = input.travel_date.trim();
    if !travel_date.is_empty() && !is_iso_date(travel_date) {
        return Err(FfiError::new("travelDate 需要 YYYY-MM-DD"));
    }
    let origin_candidates = candidate_names(input.origin_candidates, "originCandidates")?;
    let destination_candidates =
        candidate_names(input.destination_candidates, "destinationCandidates")?;
    let request = SearchRequest::from_json_str(if input.options_json.trim().is_empty() {
        "{}"
    } else {
        &input.options_json
    })
    .map_err(failure)?;
    let origins = data_source::default_origins();
    let online_ready = online_consent::is_enabled_sync(data_dir) && !travel_date.is_empty();
    let extras = SearchExtras {
        mode: input.mode.into(),
        slack: input.slack.clamp(0, 1440),
        travel_date: travel_date.to_string(),
        can_network: online_ready,
        verify_online: online_ready,
    };
    let profile = if input.mobile {
        MOBILE_PROFILE
    } else {
        DESKTOP_PROFILE
    };
    let origin_count = origin_candidates.as_ref().map_or(0, Vec::len);
    let destination_count = destination_candidates.as_ref().map_or(0, Vec::len);
    log::debug!(
        "search: from {from} to {to} date {} mode {:?} mobile {} candidates {origin_count}->{destination_count}",
        if travel_date.is_empty() {
            "(none)"
        } else {
            travel_date
        },
        input.mode,
        input.mobile
    );
    let cache_root = station_cache_root(data_dir);
    let origin_candidates_for_run = origin_candidates.clone();
    let destination_candidates_for_run = destination_candidates.clone();
    let origins_for_run = origins.clone();
    let result = run_search(
        SearchRunRequest {
            data_dir,
            db: None,
            service_date: (!travel_date.is_empty()).then_some(travel_date),
            max_arrival_days: request.max_arrival_days,
            from,
            to,
            station_policy: StationPolicy::Optional,
            discovery_budget: 0,
            ports: None,
            sync: None,
        },
        |data, _context| {
            log::debug!(
                "search: data loaded at {} ms, preparing options",
                started.elapsed().as_millis()
            );
            let mut options = request
                .resolve(&data.timetable)
                .map_err(|error| anyhow::anyhow!(error.to_string()))?;
            options.bed_rules = Some(data.seat_rules.clone());
            let known: HashSet<String> = data
                .timetable
                .display_station_names()
                .map(str::to_string)
                .collect();
            let city_index = filter_city_index(load_city_index(&cache_root), &known);
            log::debug!(
                "search: options ready at {} ms, {} stations, {} city groups",
                started.elapsed().as_millis(),
                data.timetable.stations.len(),
                city_index.len()
            );
            Ok(PreparedSearch {
                options,
                city_index,
            })
        },
        |data, prepared, _context| {
            let PreparedSearch {
                options,
                city_index,
            } = prepared;
            let mut options = options.clone();
            let origin = effective_candidates(from, &origin_candidates_for_run, city_index);
            let destination = effective_candidates(to, &destination_candidates_for_run, city_index);
            if origin_uses_city_semantics(from, &origin_candidates_for_run, city_index) {
                options.include_same_city_at_start = false;
            }
            let mut verifier = online_ready.then(|| {
                NetworkStoppedVerifier::new(
                    &origins_for_run,
                    open_status_store(data_dir),
                    jiff::Timestamp::now().as_millisecond(),
                )
            });
            let verifier = verifier
                .as_mut()
                .map(|value| value as &mut dyn train_core::StoppedVerifier);
            let outcome: train_core::SearchOutcome = match (origin, destination) {
                (None, None) => Ok::<_, anyhow::Error>(search_product(
                    data, from, to, &options, profile, &extras, verifier,
                )),
                (origin, destination) => {
                    let origin = origin.unwrap_or_else(|| vec![from.to_string()]);
                    let destination = destination.unwrap_or_else(|| vec![to.to_string()]);
                    Ok::<_, anyhow::Error>(search_product_set(
                        data,
                        &origin,
                        &destination,
                        city_index,
                        &options,
                        profile,
                        &extras,
                        verifier,
                    ))
                }
            }?;
            log::debug!(
                "search: engine returned {} journeys, {} hubs, {} ms",
                outcome.journeys.len(),
                outcome.hubs.as_ref().map_or(0, Vec::len),
                started.elapsed().as_millis()
            );
            Ok(outcome)
        },
    )
    .map_err(failure_chain)?;
    log::info!(
        "search: {} journeys, truncated {}, {} ms",
        result.outcome.journeys.len(),
        result.outcome.truncated,
        started.elapsed().as_millis()
    );
    serde_json::to_string(&result.outcome).map_err(failure)
}

/// 逐车停运状态缓存；打不开时退回纯联网核验，不影响搜索。
fn open_status_store(data_dir: &Path) -> Option<Box<dyn ServiceStatusStore>> {
    let path = data_dir.join("snapshots.db");
    match open_snapshots_db(&path).and_then(|_| SqliteIdentityStore::open(&path)) {
        Ok(store) => Some(Box::new(store)),
        Err(error) => {
            log::warn!("逐车状态缓存不可用，停运核验不落盘：{error}");
            None
        }
    }
}

struct PreparedSearch {
    options: train_core::SearchOptions,
    city_index: BTreeMap<String, Vec<String>>,
}

/// 与服务端 `POST /api/search` 的候选字段规则保持一致。
fn candidate_names(names: Option<Vec<String>>, key: &str) -> Result<Option<Vec<String>>, FfiError> {
    let Some(names) = names else {
        return Ok(None);
    };
    if names.is_empty() {
        return Err(FfiError::new(format!("{key} 不能为空")));
    }
    if names.len() > train_core::MAX_CANDIDATE_NAMES {
        return Err(FfiError::new(format!(
            "{key} 最多 {} 个名称",
            train_core::MAX_CANDIDATE_NAMES
        )));
    }
    let mut output = Vec::with_capacity(names.len());
    for raw in names {
        let name = raw.trim();
        if name.is_empty() {
            return Err(FfiError::new(format!("{key} 存在空名称")));
        }
        if output.iter().any(|existing| existing == name) {
            return Err(FfiError::new(format!("{key} 中“{name}”重复")));
        }
        output.push(name.to_string());
    }
    Ok(Some(output))
}

/// 城市名端点直接展开为城市车站集合；显式候选原样保留。
fn effective_candidates(
    name: &str,
    explicit: &Option<Vec<String>>,
    city_index: &BTreeMap<String, Vec<String>>,
) -> Option<Vec<String>> {
    explicit.clone().or_else(|| {
        let name = name.trim();
        city_index
            .contains_key(name)
            .then(|| vec![name.to_string()])
    })
}

/// 城市名出发表示“城市任一车站直接上车”，不再补出发端同城接驳。
fn origin_uses_city_semantics(
    name: &str,
    explicit: &Option<Vec<String>>,
    city_index: &BTreeMap<String, Vec<String>>,
) -> bool {
    match explicit {
        Some(names) => names
            .iter()
            .any(|name| city_index.contains_key(name.trim())),
        None => city_index.contains_key(name.trim()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("train-ffi-{label}-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn data_status_reports_install_metadata() {
        let dir = temp_dir("status");
        let status = InstallStatus {
            bundle_id: "bundle-1".to_string(),
            service_date: "2026-12-06".to_string(),
            data_version: "v9".to_string(),
            file_count: 7,
            imported_at: "2026-12-06 10:00:00".to_string(),
            last_checked_at: "2026-12-06 11:00:00".to_string(),
        };
        write_install_status(&dir, &status).unwrap();

        let json: serde_json::Value = serde_json::from_str(&data_status(&dir).unwrap()).unwrap();
        assert_eq!(json["bundleId"], "bundle-1");
        assert_eq!(json["fileCount"], 7);
        assert_eq!(json["importedAt"], "2026-12-06 10:00:00");
        assert_eq!(json["lastCheckedAt"], "2026-12-06 11:00:00");

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn last_progress_is_visible_to_the_shell() {
        let dir = temp_dir("progress");
        let ffi = TrainFfi::new(dir.to_string_lossy().into_owned());
        assert_eq!(ffi.last_progress(), "");
        ffi.set_progress("正在导入数据包 ...");
        assert_eq!(ffi.last_progress(), "正在导入数据包 ...");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn preview_data_source_reports_hosts_without_saving() {
        let dir = temp_dir("preview-source");
        let ffi = TrainFfi::new(dir.to_string_lossy().into_owned());

        let preview = ffi
            .preview_data_source(
                r#"{"schema":1,"package":{"url":"https://example.com/data.zip"}}"#.to_string(),
                true,
            )
            .unwrap();
        let json: serde_json::Value = serde_json::from_str(&preview).unwrap();

        assert_eq!(json["hosts"][0], "https://example.com");
        assert_eq!(json["summary"], "完整数据包导入");
        assert!(!data_source::path_for_data_dir(&dir).exists());

        std::fs::remove_dir_all(dir).unwrap();
    }
}
