//! 数据源配置：本地只保存一个指向 `source.json` 的 URL。
//!
//! 公开构建不内置任何上游地址。用户在设置页填写自己的数据源地址，
//! 或通过 `yizhuan data source set <url>` 写入；维护者仍可用环境变量
//! 预置私有构建的默认来源。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::lulutong_update::AsyncUpdateBridge;

pub const DATA_SOURCE_FILE: &str = "数据源.json";
pub const DATA_SOURCE_URL_ENV: &str = "YIZHUAN_DATA_SOURCE_URL";
pub const LULUTONG_VERSION_URL_ENV: &str = "YIZHUAN_LULUTONG_VERSION_URL";
pub const LULUTONG_DATA_URLS_ENV: &str = "YIZHUAN_LULUTONG_DATA_URLS";
pub const SOURCE_HINT: &str = "未配置数据源。请先在设置中填写数据源地址，或运行 `yizhuan data source set <url>`；也可以直接导入数据包。";

/// 数据源类型；与 `source.json` 的 `kind` 字段一致。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SourceKind {
    Lulutong,
    YizhuanPackage,
}

impl SourceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lulutong => "lulutong",
            Self::YizhuanPackage => "yizhuan-package",
        }
    }

    pub fn summary(self) -> &'static str {
        match self {
            Self::Lulutong => "路路通增量数据",
            Self::YizhuanPackage => "驿转完整数据包",
        }
    }
}

/// 校验后的远端数据源配置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DataSourceConfig {
    Lulutong {
        version_url: String,
        data_urls: Vec<String>,
    },
    YizhuanPackage {
        package: String,
        sha256: String,
        mirrors: Vec<String>,
    },
}

impl DataSourceConfig {
    pub fn kind(&self) -> SourceKind {
        match self {
            Self::Lulutong { .. } => SourceKind::Lulutong,
            Self::YizhuanPackage { .. } => SourceKind::YizhuanPackage,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::Lulutong {
                version_url,
                data_urls,
            } => {
                validate_url(version_url)?;
                for url in data_urls {
                    validate_url(url)?;
                }
            }
            Self::YizhuanPackage {
                package,
                sha256,
                mirrors,
            } => {
                validate_url(package)?;
                validate_sha256(sha256)?;
                for url in mirrors {
                    validate_url(url)?;
                }
            }
        }
        Ok(())
    }
}

/// `source.json` 的原始结构；字段按类型可选，解析后再做完整校验。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SourceDocument {
    schema: u32,
    kind: SourceKind,
    #[serde(default)]
    version_url: Option<String>,
    #[serde(default)]
    data_urls: Vec<String>,
    #[serde(default)]
    package: Option<String>,
    #[serde(default)]
    sha256: Option<String>,
    #[serde(default)]
    mirrors: Vec<String>,
}

/// 本地设置文件；`kind` 是上次校验成功后的缓存，仅用于展示。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataSourceFile {
    pub schema: u32,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<SourceKind>,
}

/// 数据源在设置页/CLI 中的展示状态。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DataSourceStatus {
    pub configured: bool,
    pub origin: String,
    pub url: Option<String>,
    pub kind: Option<SourceKind>,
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
    let text = text.trim_start_matches('\u{feff}');
    let document: SourceDocument =
        serde_json::from_str(text).map_err(|error| format!("数据源 JSON 解析失败：{error}"))?;
    if document.schema != 1 {
        return Err(format!(
            "不支持的数据源 schema：{}（当前只支持 1）",
            document.schema
        ));
    }
    let config = match document.kind {
        SourceKind::Lulutong => DataSourceConfig::Lulutong {
            version_url: document
                .version_url
                .ok_or_else(|| "路路通数据源缺少 versionUrl".to_string())?,
            data_urls: document.data_urls,
        },
        SourceKind::YizhuanPackage => DataSourceConfig::YizhuanPackage {
            package: document
                .package
                .ok_or_else(|| "完整数据包源缺少 package".to_string())?,
            sha256: document
                .sha256
                .ok_or_else(|| "完整数据包源缺少 sha256".to_string())?,
            mirrors: document.mirrors,
        },
    };
    config.validate()?;
    Ok(config)
}

pub async fn load_file(path: &Path) -> Result<Option<DataSourceFile>, String> {
    let text = match tokio::fs::read_to_string(path).await {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("读取数据源设置失败：{error}")),
    };
    if text.trim().is_empty() {
        return Ok(None);
    }
    let file: DataSourceFile = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|error| format!("数据源设置解析失败：{error}"))?;
    if file.schema != 1 {
        return Err(format!(
            "不支持的数据源设置 schema：{}（当前只支持 1）",
            file.schema
        ));
    }
    validate_url(&file.url)?;
    Ok(Some(file))
}

pub async fn save_file(path: &Path, file: &DataSourceFile) -> Result<(), String> {
    if file.schema != 1 {
        return Err(format!(
            "不支持的数据源设置 schema：{}（当前只支持 1）",
            file.schema
        ));
    }
    validate_url(&file.url)?;
    if let Some(parent) = path.parent()
        && let Err(error) = tokio::fs::create_dir_all(parent).await
    {
        return Err(format!("创建数据源设置目录失败：{error}"));
    }
    let text = serde_json::to_string_pretty(file)
        .map_err(|error| format!("序列化数据源设置失败：{error}"))?;
    tokio::fs::write(path, text.as_bytes())
        .await
        .map_err(|error| format!("写入数据源设置失败：{error}"))?;
    restrict_permissions(path).await?;
    Ok(())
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
    Ok(Some(DataSourceConfig::Lulutong {
        version_url,
        data_urls,
    }))
}

pub async fn status(data_dir: &Path) -> Result<DataSourceStatus, String> {
    let path = path_for_data_dir(data_dir);
    if let Some(config) = env_direct_lulutong()? {
        return Ok(DataSourceStatus {
            configured: true,
            origin: SourceOrigin::EnvLulutong.as_str().to_string(),
            url: None,
            kind: Some(config.kind()),
            summary: config.kind().summary().to_string(),
            path: path.display().to_string(),
        });
    }
    if let Some(url) = env_url() {
        return Ok(DataSourceStatus {
            configured: true,
            origin: SourceOrigin::EnvUrl.as_str().to_string(),
            url: Some(url),
            kind: None,
            summary: "由环境变量指定，更新时校验".to_string(),
            path: path.display().to_string(),
        });
    }
    match load_file(&path).await? {
        Some(file) => Ok(DataSourceStatus {
            configured: true,
            origin: SourceOrigin::File.as_str().to_string(),
            url: Some(file.url),
            kind: file.kind,
            summary: file
                .kind
                .map(|kind| kind.summary().to_string())
                .unwrap_or_else(|| "已保存，更新时校验".to_string()),
            path: path.display().to_string(),
        }),
        None => Ok(DataSourceStatus {
            configured: false,
            origin: "none".to_string(),
            url: None,
            kind: None,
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

    let (url, origin) = if let Some(url) = env_url() {
        (url, SourceOrigin::EnvUrl)
    } else {
        let path = path_for_data_dir(data_dir);
        match load_file(&path).await? {
            Some(file) => (file.url, SourceOrigin::File),
            None => return Err(SOURCE_HINT.to_string()),
        }
    };
    let config = resolve_url_async(bridge, &url).await?;
    Ok(LoadedDataSource {
        origin,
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

pub async fn save_url_async(path: &Path, url: &str, kind: SourceKind) -> Result<(), String> {
    save_file(
        path,
        &DataSourceFile {
            schema: 1,
            url: url.trim().to_string(),
            kind: Some(kind),
        },
    )
    .await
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

    #[test]
    fn parses_lulutong_source() {
        let config = parse_source_document(
            r#"{
              "schema": 1,
              "kind": "lulutong",
              "versionUrl": "https://example.com/version.json",
              "dataUrls": ["https://example.com/an.db.zip"]
            }"#,
        )
        .unwrap();
        assert_eq!(
            config,
            DataSourceConfig::Lulutong {
                version_url: "https://example.com/version.json".to_string(),
                data_urls: vec!["https://example.com/an.db.zip".to_string()],
            }
        );
    }

    #[test]
    fn parses_package_source() {
        let sha = "a".repeat(64);
        let config = parse_source_document(&format!(
            r#"{{
              "schema": 1,
              "kind": "yizhuan-package",
              "package": "https://example.com/data.zip",
              "sha256": "{sha}",
              "mirrors": ["https://mirror.example.com/data.zip"]
            }}"#
        ))
        .unwrap();
        assert_eq!(config.kind(), SourceKind::YizhuanPackage);
    }

    #[test]
    fn rejects_non_http_source() {
        let error = parse_source_document(
            r#"{
              "schema": 1,
              "kind": "lulutong",
              "versionUrl": "file:///tmp/version.json"
            }"#,
        )
        .unwrap_err();
        assert!(error.contains("http/https"));
    }

    #[test]
    fn rejects_bad_schema_and_hash() {
        let error = parse_source_document(
            r#"{"schema": 2, "kind": "lulutong", "versionUrl": "https://example.com/v"}"#,
        )
        .unwrap_err();
        assert!(error.contains("schema"));

        let error = parse_source_document(
            r#"{
              "schema": 1,
              "kind": "yizhuan-package",
              "package": "https://example.com/data.zip",
              "sha256": "abc"
            }"#,
        )
        .unwrap_err();
        assert!(error.contains("sha256"));
    }

    #[test]
    fn redacts_path_and_query() {
        assert_eq!(
            redact_url("https://example.com/secret/data.json?token=abc"),
            "https://example.com/…"
        );
    }

    #[tokio::test]
    async fn saves_and_loads_source_file() {
        let root = std::env::temp_dir().join(format!(
            "yizhuan-source-test-{}-{}",
            std::process::id(),
            jiff::Timestamp::now().as_millisecond()
        ));
        let data_dir = root.join("data");
        let path = path_for_data_dir(&data_dir);
        save_url_async(
            &path,
            "https://example.com/source.json",
            SourceKind::Lulutong,
        )
        .await
        .unwrap();
        let loaded = load_file(&path).await.unwrap().unwrap();
        assert_eq!(loaded.kind, Some(SourceKind::Lulutong));
        assert_eq!(loaded.url, "https://example.com/source.json");
        clear_file(&path).await.unwrap();
        assert!(load_file(&path).await.unwrap().is_none());
        let _ = std::fs::remove_dir_all(root);
    }
}
