//! 数据源配置：本地保存 `source.json` 地址和上次校验成功的完整配置。
//!
//! 公开构建不内置任何上游地址。用户在设置页填写自己的数据源地址，
//! 或通过 `yizhuan data source set <url>` 写入；维护者仍可用环境变量
//! 预置私有构建的默认来源。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::lulutong_update::AsyncUpdateBridge;

pub const DATA_SOURCE_SCHEMA: u32 = 2;
pub const DATA_SOURCE_FILE: &str = "数据源.json";
pub const DATA_SOURCE_URL_ENV: &str = "YIZHUAN_DATA_SOURCE_URL";
pub const LULUTONG_VERSION_URL_ENV: &str = "YIZHUAN_LULUTONG_VERSION_URL";
pub const LULUTONG_DATA_URLS_ENV: &str = "YIZHUAN_LULUTONG_DATA_URLS";
pub const SOURCE_HINT: &str = "未配置数据源。请先在设置中填写数据源地址，或运行 `yizhuan data source set <url>`；也可以直接导入数据包。";

/// 12306 在线入口；所有值只允许 scheme、host 和端口。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpstreamOrigins {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kyfw: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mobile: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web: Option<String>,
}

impl UpstreamOrigins {
    pub fn is_empty(&self) -> bool {
        self.kyfw.is_none() && self.mobile.is_none() && self.search.is_none() && self.web.is_none()
    }

    pub fn configured_names(&self) -> Vec<&'static str> {
        let mut names = Vec::new();
        if self.kyfw.is_some() {
            names.push("kyfw");
        }
        if self.mobile.is_some() {
            names.push("mobile");
        }
        if self.search.is_some() {
            names.push("search");
        }
        if self.web.is_some() {
            names.push("web");
        }
        names
    }

    pub fn validate(&self) -> Result<(), String> {
        for (name, value) in [
            ("kyfw", self.kyfw.as_deref()),
            ("mobile", self.mobile.as_deref()),
            ("search", self.search.as_deref()),
            ("web", self.web.as_deref()),
        ] {
            if let Some(value) = value {
                validate_origin(value).map_err(|error| format!("origins.{name} 无效：{error}"))?;
            }
        }
        Ok(())
    }

    pub fn normalize(&mut self) -> Result<(), String> {
        for (name, value) in [
            ("kyfw", &mut self.kyfw),
            ("mobile", &mut self.mobile),
            ("search", &mut self.search),
            ("web", &mut self.web),
        ] {
            if let Some(current) = value {
                *current = validate_origin(current)
                    .map_err(|error| format!("origins.{name} 无效：{error}"))?;
            }
        }
        Ok(())
    }

    pub fn kyfw(&self) -> Result<&str, String> {
        self.kyfw.as_deref().ok_or_else(|| missing_origin("kyfw"))
    }

    pub fn mobile(&self) -> Result<&str, String> {
        self.mobile
            .as_deref()
            .ok_or_else(|| missing_origin("mobile"))
    }

    pub fn search(&self) -> Result<&str, String> {
        self.search
            .as_deref()
            .ok_or_else(|| missing_origin("search"))
    }

    /// Referer 优先使用 `web`，缺省时回落到 `kyfw`。
    pub fn web_referer(&self) -> Result<String, String> {
        let origin = self.web.as_deref().or(self.kyfw.as_deref());
        origin
            .map(|origin| format!("{origin}/"))
            .ok_or_else(|| missing_origin("web 或 kyfw"))
    }

    pub fn kyfw_url(&self, path: &str) -> Result<String, String> {
        join_origin(self.kyfw()?, path)
    }

    pub fn mobile_url(&self, path: &str) -> Result<String, String> {
        join_origin(self.mobile()?, path)
    }

    pub fn search_url(&self, path: &str) -> Result<String, String> {
        join_origin(self.search()?, path)
    }
}

fn missing_origin(name: &str) -> String {
    format!("未配置 12306 在线入口 `{name}`。请更新数据源配置。")
}

fn join_origin(origin: &str, path: &str) -> Result<String, String> {
    if !path.starts_with('/') {
        return Err(format!("内部错误：接口路径必须以 / 开头：{path}"));
    }
    Ok(format!("{origin}{path}"))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LulutongSource {
    pub version_url: String,
    #[serde(default)]
    pub data_urls: Vec<String>,
    /// 可选的离线包 SHA-256；缺省时更新日志记录实际哈希，不阻断下载。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackageSource {
    pub url: String,
    pub sha256: String,
    #[serde(default)]
    pub mirrors: Vec<String>,
}

/// 校验后的远端数据源配置；同时也是本地设置文件缓存的结构。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DataSourceConfig {
    pub schema: u32,
    #[serde(default)]
    pub origins: UpstreamOrigins,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lulutong: Option<LulutongSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<PackageSource>,
}

impl DataSourceConfig {
    pub fn normalize(&mut self) -> Result<(), String> {
        self.origins.normalize()
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.schema != DATA_SOURCE_SCHEMA {
            return Err(format!(
                "不支持的数据源 schema：{}（当前只支持 {DATA_SOURCE_SCHEMA}）",
                self.schema
            ));
        }
        if self.origins.is_empty() && self.lulutong.is_none() && self.package.is_none() {
            return Err("数据源至少需要 origins、lulutong 或 package 之一".to_string());
        }
        self.origins.validate()?;
        if let Some(lulutong) = &self.lulutong {
            validate_url(&lulutong.version_url)?;
            for url in &lulutong.data_urls {
                validate_url(url)?;
            }
            if let Some(sha256) = &lulutong.sha256 {
                validate_sha256(sha256)?;
            }
        }
        if let Some(package) = &self.package {
            validate_url(&package.url)?;
            validate_sha256(&package.sha256)?;
            for url in &package.mirrors {
                validate_url(url)?;
            }
        }
        Ok(())
    }

    pub fn capabilities(&self) -> DataSourceCapabilities {
        DataSourceCapabilities {
            incremental_update: self.lulutong.is_some(),
            package_import: self.package.is_some(),
            online_origins: self
                .origins
                .configured_names()
                .into_iter()
                .map(str::to_string)
                .collect(),
        }
    }

    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if let Some(lulutong) = &self.lulutong {
            parts.push(format!(
                "路路通增量更新（{} 个地址）",
                lulutong.data_urls.len().max(1)
            ));
        }
        if self.package.is_some() {
            parts.push("完整数据包导入".to_string());
        }
        let names = self.origins.configured_names();
        if !names.is_empty() {
            parts.push(format!("在线入口：{}", names.join("、")));
        }
        parts.join("；")
    }

    /// 默认更新计划：增量优先，完整包只作为唯一来源或显式导入。
    pub fn preferred_update(&self) -> Option<PreferredUpdate<'_>> {
        if let Some(lulutong) = &self.lulutong {
            return Some(PreferredUpdate::Lulutong(lulutong));
        }
        self.package.as_ref().map(PreferredUpdate::Package)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreferredUpdate<'a> {
    Lulutong(&'a LulutongSource),
    Package(&'a PackageSource),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DataSourceCapabilities {
    pub incremental_update: bool,
    pub package_import: bool,
    pub online_origins: Vec<String>,
}

/// 本地设置文件；来源是远端地址、本地 `source.json`，或用户直接粘贴的内联
/// 配置。`config` 同时保存最近一次校验成功的完整内容。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DataSourceFile {
    pub schema: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<DataSourceConfig>,
}

impl DataSourceFile {
    fn validate(&mut self) -> Result<(), String> {
        if self.schema != DATA_SOURCE_SCHEMA {
            return Err(format!(
                "不支持的数据源设置 schema：{}（当前只支持 {DATA_SOURCE_SCHEMA}）",
                self.schema
            ));
        }
        match (&self.url, &self.path) {
            (Some(url), None) => validate_url(url)?,
            (None, Some(path)) => {
                if path.trim().is_empty() {
                    return Err("本地数据源路径不能为空".to_string());
                }
                if !Path::new(path).is_absolute() {
                    return Err("本地数据源路径必须是绝对路径".to_string());
                }
            }
            (None, None) if self.config.is_some() => {}
            _ => {
                return Err(
                    "数据源设置必须包含 url、path 或 config 之一，且 url 与 path 不能同时存在"
                        .to_string(),
                );
            }
        }
        if let Some(config) = &mut self.config {
            config.normalize()?;
            config.validate()?;
        }
        Ok(())
    }
}

/// 数据源在设置页/CLI 中的展示状态。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DataSourceStatus {
    pub configured: bool,
    pub origin: String,
    pub url: Option<String>,
    pub capabilities: DataSourceCapabilities,
    pub summary: String,
    pub path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceOrigin {
    File,
    EnvUrl,
    EnvLulutong,
}

impl SourceOrigin {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::EnvUrl => "env",
            Self::EnvLulutong => "env",
        }
    }
}

/// 解析后的数据源；更新入口据此分派增量下载或整包导入。
#[derive(Debug, Clone)]
pub struct LoadedDataSource {
    pub origin: SourceOrigin,
    pub url: Option<String>,
    pub config: DataSourceConfig,
}

/// 数据源设置文件与数据目录同级，避免整包导入替换 `data/` 时丢失。
pub fn path_for_data_dir(data_dir: &Path) -> PathBuf {
    data_dir.parent().unwrap_or(data_dir).join(DATA_SOURCE_FILE)
}

pub fn validate_url(url: &str) -> Result<(), String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("数据源地址不能为空".to_string());
    }
    let parsed = reqwest::Url::parse(url).map_err(|_| "数据源地址不是合法 URL".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("数据源地址只支持 http/https".to_string());
    }
    if parsed.host_str().is_none() {
        return Err("数据源地址缺少主机名".to_string());
    }
    Ok(())
}

/// 在线 origin 只接受 scheme + host + port，拒绝路径、query 和 fragment。
pub fn validate_origin(value: &str) -> Result<String, String> {
    let value = value.trim();
    if value.is_empty() {
        return Err("origin 不能为空".to_string());
    }
    let parsed = reqwest::Url::parse(value).map_err(|_| "origin 不是合法 URL".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("origin 只支持 http/https".to_string());
    }
    if parsed.host_str().is_none() {
        return Err("origin 缺少主机名".to_string());
    }
    if parsed.path() != "/" && !parsed.path().is_empty() {
        return Err("origin 不能带路径".to_string());
    }
    if parsed.query().is_some() {
        return Err("origin 不能带 query".to_string());
    }
    if parsed.fragment().is_some() {
        return Err("origin 不能带 fragment".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("origin 不能带用户名或密码".to_string());
    }
    let origin = parsed.origin();
    if !origin.is_tuple() {
        return Err("origin 必须是完整的 http/https 地址".to_string());
    }
    Ok(origin.ascii_serialization())
}

pub fn validate_sha256(value: &str) -> Result<(), String> {
    let value = value.trim();
    if value.len() != 64 || !value.chars().all(|ch| ch.is_ascii_hexdigit()) {
        return Err("sha256 需要 64 位十六进制字符串".to_string());
    }
    Ok(())
}

/// 日志里只保留协议与主机，避免把路径中的 token 写出去。
pub fn redact_url(url: &str) -> String {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return "<无效地址>".to_string();
    };
    let host = parsed.host_str().unwrap_or("");
    match parsed.port() {
        Some(port) => format!("{}://{host}:{port}/…", parsed.scheme()),
        None => format!("{}://{host}/…", parsed.scheme()),
    }
}

pub fn parse_source_document(text: &str) -> Result<DataSourceConfig, String> {
    let text = text
        .trim_start()
        .trim_start_matches('\u{feff}')
        .trim_start();
    let mut config: DataSourceConfig =
        serde_json::from_str(text).map_err(|error| format!("数据源 JSON 解析失败：{error}"))?;
    config.normalize()?;
    config.validate()?;
    Ok(config)
}

pub async fn load_file(path: &Path) -> Result<Option<DataSourceFile>, String> {
    let text = match tokio::fs::read_to_string(path).await {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("读取数据源设置失败：{error}")),
    };
    parse_file(&text)
}

/// 同步读取本地设置文件；服务启动和 CLI 外壳在进入异步上下文前使用。
pub fn load_file_sync(path: &Path) -> Result<Option<DataSourceFile>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("读取数据源设置失败：{error}")),
    };
    parse_file(&text)
}

fn parse_file(text: &str) -> Result<Option<DataSourceFile>, String> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    let mut file: DataSourceFile = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|error| format!("数据源设置解析失败：{error}"))?;
    file.validate()?;
    Ok(Some(file))
}

/// 只读本地缓存的上游配置，不联网。`path` 来源优先读取目标文件，
/// 读取失败时回落到上次校验成功的缓存。
pub fn load_config_sync(path: &Path) -> Result<Option<DataSourceConfig>, String> {
    let Some(file) = load_file_sync(path)? else {
        return Ok(None);
    };
    if let Some(source_path) = &file.path {
        match load_document_sync(Path::new(source_path)) {
            Ok(config) => return Ok(Some(config)),
            Err(_) if file.config.is_some() => return Ok(file.config),
            Err(error) => return Err(error),
        }
    }
    Ok(file.config)
}

fn load_document_sync(path: &Path) -> Result<DataSourceConfig, String> {
    let text =
        std::fs::read_to_string(path).map_err(|error| format!("读取本地数据源失败：{error}"))?;
    parse_source_document(&text)
}

/// 读取与 `data_dir` 同级的数据源设置中缓存的在线入口；缺失时返回空集合。
pub fn load_cached_origins(data_dir: &Path) -> Result<UpstreamOrigins, String> {
    let path = path_for_data_dir(data_dir);
    Ok(load_config_sync(&path)?
        .map(|config| config.origins)
        .unwrap_or_default())
}

pub async fn save_file(path: &Path, file: &DataSourceFile) -> Result<(), String> {
    let mut file = file.clone();
    file.validate()?;
    if let Some(parent) = path.parent()
        && let Err(error) = tokio::fs::create_dir_all(parent).await
    {
        return Err(format!("创建数据源设置目录失败：{error}"));
    }
    let text = serde_json::to_string_pretty(&file)
        .map_err(|error| format!("序列化数据源设置失败：{error}"))?;
    tokio::fs::write(path, text.as_bytes())
        .await
        .map_err(|error| format!("写入数据源设置失败：{error}"))?;
    restrict_permissions(path).await?;
    Ok(())
}

pub async fn save_config_async(
    path: &Path,
    url: &str,
    config: &DataSourceConfig,
) -> Result<(), String> {
    save_file(
        path,
        &DataSourceFile {
            schema: DATA_SOURCE_SCHEMA,
            url: Some(url.trim().to_string()),
            path: None,
            config: Some(config.clone()),
        },
    )
    .await
}

/// 只保存地址、稍后首次解析时再补缓存的设置文件。
pub async fn save_url_async(path: &Path, url: &str) -> Result<(), String> {
    save_file(
        path,
        &DataSourceFile {
            schema: DATA_SOURCE_SCHEMA,
            url: Some(url.trim().to_string()),
            path: None,
            config: None,
        },
    )
    .await
}

/// 保存用户直接粘贴的 `source.json` 内容；不再依赖远端地址或本地文件路径。
pub async fn save_inline_async(path: &Path, config: &DataSourceConfig) -> Result<(), String> {
    save_file(
        path,
        &DataSourceFile {
            schema: DATA_SOURCE_SCHEMA,
            url: None,
            path: None,
            config: Some(config.clone()),
        },
    )
    .await
}

/// 保存本地 `source.json` 路径；更新时重新读取文件，确保地址变更立即生效。
pub async fn save_local_async(
    path: &Path,
    source_path: &Path,
    config: &DataSourceConfig,
) -> Result<(), String> {
    let source_path = source_path
        .to_str()
        .ok_or_else(|| "本地数据源路径不是有效 UTF-8".to_string())?;
    save_file(
        path,
        &DataSourceFile {
            schema: DATA_SOURCE_SCHEMA,
            url: None,
            path: Some(source_path.to_string()),
            config: Some(config.clone()),
        },
    )
    .await
}

/// 读取并校验本地 `source.json`。
pub async fn load_document_async(source_path: &Path) -> Result<DataSourceConfig, String> {
    let text = tokio::fs::read_to_string(source_path)
        .await
        .map_err(|error| format!("读取数据源文件失败：{}：{error}", source_path.display()))?;
    if text.trim().is_empty() {
        return Err("数据源文件为空".to_string());
    }
    parse_source_document(&text)
}

pub async fn clear_file(path: &Path) -> Result<(), String> {
    match tokio::fs::remove_file(path).await {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("删除数据源设置失败：{error}")),
    }
}

async fn restrict_permissions(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        tokio::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .await
            .map_err(|error| format!("设置数据源文件权限失败：{error}"))?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

pub fn env_url() -> Option<String> {
    env_nonempty(DATA_SOURCE_URL_ENV)
}

pub fn env_direct_lulutong() -> Result<Option<DataSourceConfig>, String> {
    let Some(version_url) = env_nonempty(LULUTONG_VERSION_URL_ENV) else {
        return Ok(None);
    };
    validate_url(&version_url)?;
    let data_urls: Vec<String> = std::env::var(LULUTONG_DATA_URLS_ENV)
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .collect();
    for url in &data_urls {
        validate_url(url)?;
    }
    let config = DataSourceConfig {
        schema: DATA_SOURCE_SCHEMA,
        origins: UpstreamOrigins::default(),
        lulutong: Some(LulutongSource {
            version_url,
            data_urls,
            sha256: None,
        }),
        package: None,
    };
    config.validate()?;
    Ok(Some(config))
}

fn status_for(
    path: &Path,
    origin: SourceOrigin,
    url: Option<String>,
    config: Option<&DataSourceConfig>,
    summary: String,
) -> DataSourceStatus {
    let capabilities = config
        .map(DataSourceConfig::capabilities)
        .unwrap_or_default();
    DataSourceStatus {
        configured: true,
        origin: origin.as_str().to_string(),
        url,
        capabilities,
        summary,
        path: path.display().to_string(),
    }
}

pub async fn status(data_dir: &Path) -> Result<DataSourceStatus, String> {
    let path = path_for_data_dir(data_dir);
    if let Some(config) = env_direct_lulutong()? {
        return Ok(status_for(
            &path,
            SourceOrigin::EnvLulutong,
            None,
            Some(&config),
            config.summary(),
        ));
    }
    if let Some(url) = env_url() {
        return Ok(status_for(
            &path,
            SourceOrigin::EnvUrl,
            Some(url),
            None,
            "由环境变量指定，更新时校验".to_string(),
        ));
    }
    match load_file(&path).await? {
        Some(file) => {
            let (url, config, summary) = if let Some(source_path) = &file.path {
                let summary = match load_document_async(Path::new(source_path)).await {
                    Ok(config) => {
                        let summary = format!("本地来源 {}：{}", source_path, config.summary());
                        return Ok(status_for(
                            &path,
                            SourceOrigin::File,
                            None,
                            Some(&config),
                            summary,
                        ));
                    }
                    Err(error) => match &file.config {
                        Some(config) => format!(
                            "本地来源 {}（当前读取失败）：{}；缓存：{}",
                            source_path,
                            error,
                            config.summary()
                        ),
                        None => format!("本地来源 {}（当前读取失败）：{error}", source_path),
                    },
                };
                (None, file.config.as_ref(), summary)
            } else {
                (
                    file.url.clone(),
                    file.config.as_ref(),
                    file.config
                        .as_ref()
                        .map(DataSourceConfig::summary)
                        .unwrap_or_else(|| "已保存，更新时校验".to_string()),
                )
            };
            Ok(status_for(&path, SourceOrigin::File, url, config, summary))
        }
        None => Ok(DataSourceStatus {
            configured: false,
            origin: "none".to_string(),
            url: None,
            capabilities: DataSourceCapabilities::default(),
            summary: "未配置，可导入数据包或填写数据源地址".to_string(),
            path: path.display().to_string(),
        }),
    }
}

pub async fn resolve_async<B: AsyncUpdateBridge + ?Sized>(
    bridge: &B,
    data_dir: &Path,
) -> Result<LoadedDataSource, String> {
    if let Some(config) = env_direct_lulutong()? {
        return Ok(LoadedDataSource {
            origin: SourceOrigin::EnvLulutong,
            url: None,
            config,
        });
    }

    if let Some(url) = env_url() {
        let config = resolve_url_async(bridge, &url).await?;
        return Ok(LoadedDataSource {
            origin: SourceOrigin::EnvUrl,
            url: Some(url),
            config,
        });
    }

    let path = path_for_data_dir(data_dir);
    let Some(file) = load_file(&path).await? else {
        return Err(SOURCE_HINT.to_string());
    };
    if let Some(source_path) = &file.path {
        let config = load_document_async(Path::new(source_path)).await?;
        return Ok(LoadedDataSource {
            origin: SourceOrigin::File,
            url: None,
            config,
        });
    }
    if let Some(config) = file.config {
        return Ok(LoadedDataSource {
            origin: SourceOrigin::File,
            url: file.url,
            config,
        });
    }

    // 只存 URL 的设置文件：联网补一次缓存。
    let url = file.url.ok_or_else(|| "数据源设置缺少地址".to_string())?;
    let config = resolve_url_async(bridge, &url).await?;
    save_config_async(&path, &url, &config).await?;
    Ok(LoadedDataSource {
        origin: SourceOrigin::File,
        url: Some(url),
        config,
    })
}

pub async fn resolve_url_async<B: AsyncUpdateBridge + ?Sized>(
    bridge: &B,
    url: &str,
) -> Result<DataSourceConfig, String> {
    validate_url(url)?;
    let text = bridge
        .fetch_text(url.trim())
        .await
        .map_err(|error| format!("读取数据源失败：{error}"))?;
    parse_source_document(&text)
}

fn env_nonempty(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> DataSourceConfig {
        DataSourceConfig {
            schema: DATA_SOURCE_SCHEMA,
            origins: UpstreamOrigins {
                kyfw: Some("https://kyfw.example.com".to_string()),
                mobile: Some("https://mobile.example.com".to_string()),
                search: Some("https://search.example.com".to_string()),
                web: None,
            },
            lulutong: Some(LulutongSource {
                version_url: "https://example.com/android.ver".to_string(),
                data_urls: vec!["https://example.com/an.db.zip".to_string()],
                sha256: None,
            }),
            package: Some(PackageSource {
                url: "https://example.com/data.zip".to_string(),
                sha256: "a".repeat(64),
                mirrors: vec!["https://mirror.example.com/data.zip".to_string()],
            }),
        }
    }

    #[test]
    fn parses_full_v2_source() {
        let config = parse_source_document(
            r#"{
              "schema": 2,
              "origins": {
                "kyfw": "https://kyfw.example.com/",
                "mobile": "https://mobile.example.com",
                "search": "https://search.example.com"
              },
              "lulutong": {
                "versionUrl": "https://example.com/android.ver",
                "dataUrls": ["https://example.com/an.db.zip"]
              },
              "package": {
                "url": "https://example.com/data.zip",
                "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                "mirrors": []
              }
            }"#,
        )
        .unwrap();
        assert_eq!(
            config.origins.kyfw.as_deref(),
            Some("https://kyfw.example.com")
        );
        assert!(config.capabilities().incremental_update);
        assert!(config.capabilities().package_import);
        assert_eq!(
            config.capabilities().online_origins,
            vec!["kyfw", "mobile", "search"]
        );
    }

    #[test]
    fn parses_origins_only_and_package_only() {
        let origins =
            parse_source_document(r#"{"schema":2,"origins":{"kyfw":"https://example.com"}}"#)
                .unwrap();
        assert!(origins.lulutong.is_none());
        assert!(origins.package.is_none());
        assert_eq!(
            origins.origins.kyfw_url("/otn/leftTicket/init").unwrap(),
            "https://example.com/otn/leftTicket/init"
        );

        let package = parse_source_document(&format!(
            r#"{{"schema":2,"package":{{"url":"https://example.com/data.zip","sha256":"{}"}}}}"#,
            "b".repeat(64)
        ))
        .unwrap();
        assert!(matches!(
            package.preferred_update(),
            Some(PreferredUpdate::Package(_))
        ));
    }

    #[test]
    fn prefers_incremental_when_both_exist() {
        assert!(matches!(
            sample().preferred_update(),
            Some(PreferredUpdate::Lulutong(_))
        ));
    }

    #[test]
    fn rejects_schema_one_and_empty_document() {
        let error = parse_source_document(
            r#"{"schema":1,"kind":"lulutong","versionUrl":"https://example.com/v"}"#,
        )
        .unwrap_err();
        assert!(error.contains("schema"));

        let error = parse_source_document(r#"{"schema":2}"#).unwrap_err();
        assert!(error.contains("至少需要"));
    }

    #[test]
    fn rejects_missing_schema() {
        let error =
            parse_source_document(r#"{"origins":{"kyfw":"https://example.com"}}"#).unwrap_err();
        assert!(error.contains("schema"), "unexpected error: {error}");

        let error = parse_source_document("{}").unwrap_err();
        assert!(error.contains("schema"), "unexpected error: {error}");
    }

    #[test]
    fn rejects_origin_with_path_and_unknown_key() {
        let error =
            parse_source_document(r#"{"schema":2,"origins":{"kyfw":"https://example.com/otn"}}"#)
                .unwrap_err();
        assert!(error.contains("路径"));

        let error =
            parse_source_document(r#"{"schema":2,"origins":{"unknown":"https://example.com"}}"#)
                .unwrap_err();
        assert!(error.contains("unknown"));
    }

    #[test]
    fn rejects_non_http_source_and_bad_hash() {
        let error = parse_source_document(
            r#"{"schema":2,"lulutong":{"versionUrl":"file:///tmp/version.json"}}"#,
        )
        .unwrap_err();
        assert!(error.contains("http/https"));

        let error = parse_source_document(
            r#"{"schema":2,"package":{"url":"https://example.com/data.zip","sha256":"abc"}}"#,
        )
        .unwrap_err();
        assert!(error.contains("sha256"));

        let error = parse_source_document(
            r#"{"schema":2,"lulutong":{"versionUrl":"https://example.com/android.ver","sha256":"abc"}}"#,
        )
        .unwrap_err();
        assert!(error.contains("sha256"));

        let hash = "a".repeat(64);
        let config = parse_source_document(&format!(
            r#"{{"schema":2,"lulutong":{{"versionUrl":"https://example.com/android.ver","sha256":"{hash}"}}}}"#
        ))
        .unwrap();
        assert_eq!(
            config.lulutong.unwrap().sha256.as_deref(),
            Some(hash.as_str())
        );
    }

    #[test]
    fn normalizes_origin_and_builds_referer() {
        assert_eq!(
            validate_origin("https://example.com:8443/").unwrap(),
            "https://example.com:8443"
        );
        let origins = UpstreamOrigins {
            kyfw: Some("https://example.com".to_string()),
            ..UpstreamOrigins::default()
        };
        assert_eq!(origins.web_referer().unwrap(), "https://example.com/");
    }

    #[test]
    fn redacts_path_and_query() {
        assert_eq!(
            redact_url("https://example.com/secret/data.json?token=abc"),
            "https://example.com/…"
        );
    }

    #[tokio::test]
    async fn saves_and_loads_cached_config() {
        let root = std::env::temp_dir().join(format!(
            "yizhuan-source-test-{}-{}",
            std::process::id(),
            jiff::Timestamp::now().as_millisecond()
        ));
        let data_dir = root.join("data");
        let path = path_for_data_dir(&data_dir);
        save_config_async(&path, "https://example.com/source.json", &sample())
            .await
            .unwrap();
        let loaded = load_file(&path).await.unwrap().unwrap();
        assert_eq!(loaded.schema, DATA_SOURCE_SCHEMA);
        assert_eq!(
            loaded.url.as_deref(),
            Some("https://example.com/source.json")
        );
        assert!(loaded.config.unwrap().capabilities().incremental_update);
        clear_file(&path).await.unwrap();
        assert!(load_file(&path).await.unwrap().is_none());
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn saves_and_resolves_inline_source() {
        struct NoopBridge;

        #[async_trait::async_trait]
        impl AsyncUpdateBridge for NoopBridge {
            async fn fetch_text(&self, _url: &str) -> Result<String, String> {
                Err("内联来源不应联网".to_string())
            }

            async fn download(
                &self,
                _url: &str,
                _target: &Path,
            ) -> Result<crate::lulutong_update::DownloadReceipt, String> {
                Err("内联来源不应联网".to_string())
            }
        }

        let root = std::env::temp_dir().join(format!(
            "yizhuan-inline-source-test-{}-{}",
            std::process::id(),
            jiff::Timestamp::now().as_millisecond()
        ));
        let data_dir = root.join("data");
        let settings = path_for_data_dir(&data_dir);
        let config = parse_source_document(
            r#"{"schema":2,"lulutong":{"versionUrl":"https://example.com/android.ver","dataUrls":[]}}"#,
        )
        .unwrap();
        save_inline_async(&settings, &config).await.unwrap();

        let file = load_file(&settings).await.unwrap().unwrap();
        assert_eq!(file.url, None);
        assert_eq!(file.path, None);
        assert!(file.config.is_some());

        let loaded = resolve_async(&NoopBridge, &data_dir).await.unwrap();
        assert_eq!(
            loaded.config.lulutong.unwrap().version_url,
            "https://example.com/android.ver"
        );
        let status = status(&data_dir).await.unwrap();
        assert_eq!(status.origin, "file");
        assert_eq!(status.url, None);
        assert!(status.capabilities.incremental_update);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn loads_cached_origins_without_network() {
        let root = std::env::temp_dir().join(format!(
            "yizhuan-origin-cache-test-{}-{}",
            std::process::id(),
            jiff::Timestamp::now().as_millisecond()
        ));
        let data_dir = root.join("data");
        let path = path_for_data_dir(&data_dir);
        std::fs::create_dir_all(&root).unwrap();
        let file = DataSourceFile {
            schema: DATA_SOURCE_SCHEMA,
            url: Some("https://example.com/source.json".to_string()),
            path: None,
            config: Some(sample()),
        };
        std::fs::write(&path, serde_json::to_string(&file).unwrap()).unwrap();

        let origins = load_cached_origins(&data_dir).unwrap();
        assert_eq!(origins.kyfw.as_deref(), Some("https://kyfw.example.com"));
        assert_eq!(
            origins.mobile.as_deref(),
            Some("https://mobile.example.com")
        );
        assert_eq!(origins.web_referer().unwrap(), "https://kyfw.example.com/");
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn saves_and_rereads_local_source() {
        struct NoopBridge;

        #[async_trait::async_trait]
        impl AsyncUpdateBridge for NoopBridge {
            async fn fetch_text(&self, _url: &str) -> Result<String, String> {
                Err("本地来源不应联网".to_string())
            }

            async fn download(
                &self,
                _url: &str,
                _target: &Path,
            ) -> Result<crate::lulutong_update::DownloadReceipt, String> {
                Err("本地来源不应联网".to_string())
            }
        }

        let root = std::env::temp_dir().join(format!(
            "yizhuan-local-source-test-{}-{}",
            std::process::id(),
            jiff::Timestamp::now().as_millisecond()
        ));
        let data_dir = root.join("data");
        let settings = path_for_data_dir(&data_dir);
        let source_path = root.join("source.json");
        tokio::fs::create_dir_all(&root).await.unwrap();
        tokio::fs::write(
            &source_path,
            r#"{"schema":2,"lulutong":{"versionUrl":"https://example.com/android.ver","dataUrls":[]}}"#,
        )
        .await
        .unwrap();
        let config = load_document_async(&source_path).await.unwrap();
        save_local_async(&settings, &source_path, &config)
            .await
            .unwrap();

        let file = load_file(&settings).await.unwrap().unwrap();
        assert_eq!(file.url, None);
        assert_eq!(file.path.as_deref(), source_path.to_str());

        tokio::fs::write(
            &source_path,
            r#"{"schema":2,"lulutong":{"versionUrl":"https://changed.example.com/android.ver","dataUrls":[]}}"#,
        )
        .await
        .unwrap();
        let loaded = resolve_async(&NoopBridge, &data_dir).await.unwrap();
        assert_eq!(
            loaded.config.lulutong.unwrap().version_url,
            "https://changed.example.com/android.ver"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn rejects_ambiguous_or_empty_source_settings() {
        let root = std::env::temp_dir().join(format!(
            "yizhuan-source-shape-test-{}-{}",
            std::process::id(),
            jiff::Timestamp::now().as_millisecond()
        ));
        let path = root.join("数据源.json");
        tokio::fs::create_dir_all(&root).await.unwrap();
        tokio::fs::write(
            &path,
            r#"{"schema":2,"url":"https://example.com/source.json","path":"/tmp/source.json"}"#,
        )
        .await
        .unwrap();
        let error = load_file(&path).await.unwrap_err();
        assert!(error.contains("不能同时存在"));

        tokio::fs::write(&path, r#"{"schema":2}"#).await.unwrap();
        let error = load_file(&path).await.unwrap_err();
        assert!(error.contains("必须包含"));
        let _ = std::fs::remove_dir_all(root);
    }
}
