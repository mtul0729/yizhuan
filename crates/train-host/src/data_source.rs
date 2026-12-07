//! 数据源配置：本地保存 `source.json` 地址和上次校验成功的完整配置。
//!
//! 公开构建不内置任何上游地址。用户在设置页填写自己的数据源地址，
//! 或通过 `yizhuan data source set <url>` 写入；维护者仍可用环境变量
//! 预置私有构建的默认来源。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::lulutong_update::AsyncUpdateBridge;

pub const DATA_SOURCE_SCHEMA: u32 = 1;
pub const DATA_SOURCE_FILE: &str = "数据源.json";
pub const DATA_SOURCE_URL_ENV: &str = "YIZHUAN_DATA_SOURCE_URL";
pub const LULUTONG_VERSION_URL_ENV: &str = "YIZHUAN_LULUTONG_VERSION_URL";
pub const KYFW_ORIGIN_ENV: &str = "YIZHUAN_12306_KYFW_ORIGIN";
pub const MOBILE_ORIGIN_ENV: &str = "YIZHUAN_12306_MOBILE_ORIGIN";
pub const SEARCH_ORIGIN_ENV: &str = "YIZHUAN_12306_SEARCH_ORIGIN";
pub const WEB_ORIGIN_ENV: &str = "YIZHUAN_12306_WEB_ORIGIN";
pub const DEFAULT_KYFW_ORIGIN: &str = "https://kyfw.12306.cn";
pub const DEFAULT_MOBILE_ORIGIN: &str = "https://mobile.12306.cn";
pub const DEFAULT_SEARCH_ORIGIN: &str = "https://search.12306.cn";
pub const SOURCE_HINT: &str = "未配置数据源。请先在设置中填写 `source.json` 地址，或运行 `yizhuan data source set <url>`；也可以直接导入数据包。";
const LEGACY_SCHEMA_MESSAGE: &str =
    "旧版 schema 2 数据源不再支持：在线配置已移出数据源。请重新选择 \
     lulutong.versionUrl 或 package.url，并到设置中单独开启在线查询。";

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
    format!("缺少 12306 在线入口 `{name}`。请检查部署环境变量。")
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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackageSource {
    pub url: String,
}

/// 校验后的远端数据源配置；同时也是本地设置文件缓存的结构。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DataSourceConfig {
    pub schema: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lulutong: Option<LulutongSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<PackageSource>,
}

impl DataSourceConfig {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema != DATA_SOURCE_SCHEMA {
            if self.schema == 2 {
                return Err(LEGACY_SCHEMA_MESSAGE.to_string());
            }
            return Err(format!(
                "不支持的数据源 schema：{}（当前只支持 {DATA_SOURCE_SCHEMA}）",
                self.schema
            ));
        }
        if self.lulutong.is_none() && self.package.is_none() {
            return Err("数据源至少需要 lulutong 或 package 之一".to_string());
        }
        if let Some(lulutong) = &self.lulutong {
            validate_url(&lulutong.version_url)?;
        }
        if let Some(package) = &self.package {
            validate_url(&package.url)?;
        }
        Ok(())
    }

    pub fn capabilities(&self) -> DataSourceCapabilities {
        DataSourceCapabilities {
            incremental_update: self.lulutong.is_some(),
            package_import: self.package.is_some(),
        }
    }

    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if self.lulutong.is_some() {
            parts.push("离线增量更新".to_string());
        }
        if self.package.is_some() {
            parts.push("完整数据包导入".to_string());
        }
        parts.join("；")
    }

    /// 用户文件里出现的来源主机；界面只展示这些值，不显示完整路径。
    pub fn hosts(&self) -> Vec<String> {
        let mut hosts = Vec::new();
        if let Some(lulutong) = &self.lulutong {
            push_host(&mut hosts, &lulutong.version_url);
        }
        if let Some(package) = &self.package {
            push_host(&mut hosts, &package.url);
        }
        hosts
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
    pub hosts: Vec<String>,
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
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|error| format!("数据源 JSON 解析失败：{error}"))?;
    if value.get("schema").and_then(serde_json::Value::as_u64) == Some(2) {
        return Err(LEGACY_SCHEMA_MESSAGE.to_string());
    }
    let config: DataSourceConfig = serde_json::from_value(value)
        .map_err(|error| format!("数据源 JSON 解析失败：{error}"))?;
    config.validate()?;
    Ok(config)
}

fn push_host(hosts: &mut Vec<String>, url: &str) {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return;
    };
    let Some(host) = parsed.host_str() else {
        return;
    };
    let display = match parsed.port() {
        Some(port) => format!("{}://{host}:{port}", parsed.scheme()),
        None => format!("{}://{host}", parsed.scheme()),
    };
    if !hosts.contains(&display) {
        hosts.push(display);
    }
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
    let text = text.trim_start_matches('\u{feff}');
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|error| format!("数据源设置解析失败：{error}"))?;
    if value.get("schema").and_then(serde_json::Value::as_u64) == Some(2) {
        return Err(LEGACY_SCHEMA_MESSAGE.to_string());
    }
    let mut file: DataSourceFile = serde_json::from_value(value)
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

/// 应用自带的 12306 入口；不来自用户数据源。部署时可用环境变量覆盖。
pub fn default_origins() -> UpstreamOrigins {
    let mut origins = UpstreamOrigins {
        kyfw: Some(origin_env(KYFW_ORIGIN_ENV, DEFAULT_KYFW_ORIGIN)),
        mobile: Some(origin_env(MOBILE_ORIGIN_ENV, DEFAULT_MOBILE_ORIGIN)),
        search: Some(origin_env(SEARCH_ORIGIN_ENV, DEFAULT_SEARCH_ORIGIN)),
        web: env_nonempty(WEB_ORIGIN_ENV),
    };
    if let Err(error) = origins.normalize() {
        eprintln!("在线入口环境变量无效，改用内置入口：{error}");
        return UpstreamOrigins {
            kyfw: Some(DEFAULT_KYFW_ORIGIN.to_string()),
            mobile: Some(DEFAULT_MOBILE_ORIGIN.to_string()),
            search: Some(DEFAULT_SEARCH_ORIGIN.to_string()),
            web: None,
        };
    }
    origins
}

fn origin_env(name: &str, default: &str) -> String {
    env_nonempty(name).unwrap_or_else(|| default.to_string())
}

pub async fn save_file(path: &Path, file: &DataSourceFile) -> Result<(), String> {
    let mut file = file.clone();
    file.schema = DATA_SOURCE_SCHEMA;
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
    let config = DataSourceConfig {
        schema: DATA_SOURCE_SCHEMA,
        lulutong: Some(LulutongSource { version_url }),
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
    let hosts = config.map(DataSourceConfig::hosts).unwrap_or_default();
    DataSourceStatus {
        configured: true,
        origin: origin.as_str().to_string(),
        url,
        capabilities,
        summary,
        hosts,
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
            hosts: Vec::new(),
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
            lulutong: Some(LulutongSource {
                version_url: "https://example.com/android.ver".to_string(),
            }),
            package: Some(PackageSource {
                url: "https://example.com/data.zip".to_string(),
            }),
        }
    }

    #[test]
    fn parses_lulutong_and_package() {
        let config = parse_source_document(
            r#"{"schema":1,"lulutong":{"versionUrl":"https://example.com/android.ver"}}"#,
        )
        .unwrap();
        assert!(config.capabilities().incremental_update);
        assert!(!config.capabilities().package_import);
        assert_eq!(config.hosts(), vec!["https://example.com"]);

        let config = parse_source_document(
            r#"{"schema":1,"package":{"url":"https://files.example.com/data.zip"}}"#,
        )
        .unwrap();
        assert!(!config.capabilities().incremental_update);
        assert!(config.capabilities().package_import);
        assert_eq!(config.hosts(), vec!["https://files.example.com"]);
    }

    #[test]
    fn rejects_online_and_transport_fields() {
        for document in [
            r#"{"schema":1,"origins":{"kyfw":"https://example.com"},"package":{"url":"https://example.com/data.zip"}}"#,
            r#"{"schema":1,"lulutong":{"versionUrl":"https://example.com/android.ver","dataUrls":["https://example.com/an.db"]}}"#,
            r#"{"schema":1,"lulutong":{"versionUrl":"https://example.com/android.ver","sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}}"#,
            r#"{"schema":1,"package":{"url":"https://example.com/data.zip","sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}}"#,
            r#"{"schema":1,"package":{"url":"https://example.com/data.zip","mirrors":["https://mirror.example.com/data.zip"]}}"#,
        ] {
            let error = parse_source_document(document).unwrap_err();
            assert!(
                error.contains("unknown field"),
                "unexpected error for {document}: {error}"
            );
        }
    }

    #[test]
    fn prefers_incremental_when_both_exist() {
        assert!(matches!(
            sample().preferred_update(),
            Some(PreferredUpdate::Lulutong(_))
        ));
    }

    #[test]
    fn rejects_old_schema_and_empty_document() {
        let error = parse_source_document(
            r#"{"schema":2,"kind":"lulutong","versionUrl":"https://example.com/v"}"#,
        )
        .unwrap_err();
        assert!(error.contains("在线配置已移出数据源"), "unexpected error: {error}");
        assert!(error.contains("单独开启在线查询"), "unexpected error: {error}");

        let error = parse_source_document(r#"{"schema":1}"#).unwrap_err();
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
            parse_source_document(r#"{"schema":1,"lulutong":{"unknown":"https://example.com"}}"#)
                .unwrap_err();
        assert!(error.contains("unknown"));
    }

    #[test]
    fn rejects_non_http_source() {
        let error = parse_source_document(
            r#"{"schema":1,"lulutong":{"versionUrl":"file:///tmp/version.json"}}"#,
        )
        .unwrap_err();
        assert!(error.contains("http/https"));

        let error = parse_source_document(
            r#"{"schema":1,"package":{"url":"https://example.com/data.zip","sha256":"abc"}}"#,
        )
        .unwrap_err();
        assert!(error.contains("unknown field"));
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
            r#"{"schema":1,"lulutong":{"versionUrl":"https://example.com/android.ver"}}"#,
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
            r#"{"schema":1,"lulutong":{"versionUrl":"https://example.com/android.ver"}}"#,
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
            r#"{"schema":1,"lulutong":{"versionUrl":"https://changed.example.com/android.ver"}}"#,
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
            r#"{"schema":1,"url":"https://example.com/source.json","path":"/tmp/source.json"}"#,
        )
        .await
        .unwrap();
        let error = load_file(&path).await.unwrap_err();
        assert!(error.contains("不能同时存在"));

        tokio::fs::write(&path, r#"{"schema":1}"#).await.unwrap();
        let error = load_file(&path).await.unwrap_err();
        assert!(error.contains("必须包含"));
        let _ = std::fs::remove_dir_all(root);
    }
}
