//! Rust 核心的 UniFFI 边界：Android 等平台外壳直接调用，不经过本地 HTTP 服务。
//!
//! 这里只做参数编排与 JSON 序列化，搜索与快照读取全部复用 `train-core` /
//! `train-host`；字段命名与现有 `/api/*` 响应保持一致。

mod snapshots;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use train_core::{
    DESKTOP_PROFILE, MOBILE_PROFILE, SearchExtras, SearchMode as CoreSearchMode, SearchRequest,
    is_iso_date, search_product,
};
use train_host::data::TIMETABLE_FILE;
use train_host::data_source::{self, PreferredUpdate};
use train_host::lulutong_update::AsyncNetworkBridge;
use train_host::manifest::read_timetable_header_blocking;
use train_host::package_update::{
    import_package_zip as import_zip, inspect_package_zip, install_package_source_async,
};
use train_host::search_run::{SearchRunRequest, StationPolicy, run as run_search};
use train_host::snapshots::{ImportOptions, import_package as import_data_package};
use train_host::update_runner::{LocalUpdateRunner, UpdateRequest, UpdateRunner};

uniffi::setup_scaffolding!("train_ffi");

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
}

fn failure(error: impl std::fmt::Display) -> FfiError {
    FfiError::new(error.to_string())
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
}

/// 绑定到某个数据目录的核心客户端。
#[derive(uniffi::Object)]
pub struct TrainFfi {
    data_dir: PathBuf,
}

#[uniffi::export]
impl TrainFfi {
    #[uniffi::constructor]
    pub fn new(data_dir: String) -> Arc<Self> {
        Arc::new(Self {
            data_dir: data_dir.into(),
        })
    }

    /// 离线产品搜索；返回与 `POST /api/search` 相同的 `SearchOutcome` JSON。
    ///
    /// `options_json` 是搜索参数对象，`mode` 为 `normal` / `multi` / `split`；
    /// `mobile` 选择移动端性能档位。当前 FFI 明确不联网，也不做快照自动同步。
    pub fn search(&self, input: SearchInput) -> Result<String, FfiError> {
        search(&self.data_dir, input)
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

    /// 导入朋友分享的完整数据包目录；成功后整体替换本机数据目录。
    pub fn import_package(&self, source: String) -> Result<String, FfiError> {
        let runtime = runtime()?;
        let summary = runtime
            .block_on(import_data_package(
                Path::new(&source),
                &self.data_dir,
                ImportOptions { force: true },
            ))
            .map_err(failure)?;
        Ok(serde_json::json!({
            "bundleId": summary.manifest.bundle_id,
            "serviceDate": summary.manifest.service_date,
            "dataVersion": summary.manifest.data_version,
            "baseFiles": summary.base_files,
        })
        .to_string())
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
        let runtime = runtime()?;
        let summary = runtime
            .block_on(import_zip(
                Path::new(&path),
                &self.cache_root(),
                &self.data_dir,
            ))
            .map_err(FfiError::new)?;
        Ok(serde_json::json!({
            "bundleId": summary.manifest.bundle_id,
            "serviceDate": summary.manifest.service_date,
            "dataVersion": summary.manifest.data_version,
            "baseFiles": summary.base_files,
        })
        .to_string())
    }

    /// 返回本机数据源设置；地址只展示协议与主机，避免泄露路径中的 token。
    pub fn data_source_status(&self) -> Result<String, FfiError> {
        data_source_status(&self.data_dir)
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

    /// 一次完成地址校验、保存和首次导入。
    ///
    /// `import_now` 为 `true` 时校验成功后立即按已保存配置更新数据；失败不会回滚
    /// 已保存的设置，错误消息带阶段前缀，调用方据此保留输入并提示重试。
    pub fn connect_data_source(&self, url: String, import_now: bool) -> Result<String, FfiError> {
        let runtime = runtime()?;
        let url = url.trim();
        let config = runtime
            .block_on(data_source::resolve_url_async(&AsyncNetworkBridge, url))
            .map_err(|error| FfiError::new(format!("地址校验失败：{error}")))?;
        let path = data_source::path_for_data_dir(&self.data_dir);
        runtime
            .block_on(data_source::save_config_async(&path, url, &config))
            .map_err(|error| FfiError::new(format!("保存数据源失败：{error}")))?;
        if !import_now {
            let status = data_source_status(&self.data_dir)?;
            let mut output = match serde_json::from_str::<serde_json::Value>(&status) {
                Ok(serde_json::Value::Object(map)) => map,
                _ => serde_json::Map::new(),
            };
            output.insert("connected".to_string(), serde_json::Value::Bool(true));
            output.insert("imported".to_string(), serde_json::Value::Bool(false));
            return Ok(serde_json::Value::Object(output).to_string());
        }
        let loaded = data_source::LoadedDataSource {
            origin: data_source::SourceOrigin::File,
            url: Some(url.to_string()),
            config,
        };
        let mut output = self
            .update_with_loaded(&runtime, &loaded)
            .map_err(|error| FfiError::new(format!("导入失败：{error}")))?;
        if let serde_json::Value::Object(map) = &mut output {
            map.insert("connected".to_string(), serde_json::Value::Bool(true));
            map.insert("imported".to_string(), serde_json::Value::Bool(true));
        }
        Ok(output.to_string())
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
        let runtime = runtime()?;
        let loaded = runtime
            .block_on(data_source::resolve_async(
                &AsyncNetworkBridge,
                &self.data_dir,
            ))
            .map_err(FfiError::new)?;
        Ok(self.update_with_loaded(&runtime, &loaded)?.to_string())
    }
}

impl TrainFfi {
    fn cache_root(&self) -> PathBuf {
        self.data_dir
            .parent()
            .unwrap_or(&self.data_dir)
            .join("cache")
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
                let runner = LocalUpdateRunner::with_tokio_pool(self.data_dir.clone(), cache_root);
                let report = runtime
                    .block_on(runner.update(&UpdateRequest {
                        service_date: jiff::ZonedDateTime::now().date().to_string(),
                        include_temp: false,
                        add_stations: true,
                        now_ms: jiff::Timestamp::now().as_millisecond(),
                    }))
                    .map_err(FfiError::new)?;
                if !report.outcome.success {
                    return Err(FfiError::new(report.outcome.message));
                }
                Ok(serde_json::json!({
                    "updated": true,
                    "serviceDate": report.outcome.service_date,
                    "dataVersion": report.outcome.version,
                    "trainCount": report.outcome.train_count,
                }))
            }
            Some(PreferredUpdate::Package(package)) => {
                let summary = runtime
                    .block_on(install_package_source_async(
                        &AsyncNetworkBridge,
                        &cache_root,
                        &self.data_dir,
                        package,
                        &|_line| {},
                    ))
                    .map_err(FfiError::new)?;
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
        "path": status.path,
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
    Ok(serde_json::json!({
        "ready": ready,
        "path": data_dir.display().to_string(),
        "serviceDate": header.service_date,
        "dataVersion": header.data_version,
    })
    .to_string())
}

fn search(data_dir: &Path, input: SearchInput) -> Result<String, FfiError> {
    let from = input.from.trim();
    let to = input.to.trim();
    if from.is_empty() || to.is_empty() {
        return Err(FfiError::new("出发站与目的站不能为空"));
    }
    let travel_date = input.travel_date.trim();
    if !travel_date.is_empty() && !is_iso_date(travel_date) {
        return Err(FfiError::new("travelDate 需要 YYYY-MM-DD"));
    }
    let request = SearchRequest::from_json_str(if input.options_json.trim().is_empty() {
        "{}"
    } else {
        &input.options_json
    })
    .map_err(failure)?;
    let extras = SearchExtras {
        mode: input.mode.into(),
        slack: input.slack.clamp(0, 1440),
        travel_date: travel_date.to_string(),
        can_network: false,
        verify_online: false,
    };
    let profile = if input.mobile {
        MOBILE_PROFILE
    } else {
        DESKTOP_PROFILE
    };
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
            let mut options = request
                .resolve(&data.timetable)
                .map_err(|error| anyhow::anyhow!(error.to_string()))?;
            options.bed_rules = Some(data.seat_rules.clone());
            Ok(options)
        },
        |data, options, _context| {
            Ok(search_product(
                data, from, to, options, profile, &extras, None,
            ))
        },
    )
    .map_err(failure)?;
    serde_json::to_string(&result.outcome).map_err(failure)
}
