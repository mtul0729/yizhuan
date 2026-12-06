//! 数据源连通性探测：逐个检查版本地址与下载镜像。
//!
//! 版本地址读取完整响应；数据地址只发 `Range: bytes=0-0`，拿到状态与
//! 声明大小后立即断开，避免检查命令下载整包。单个地址失败不阻断其余探测。

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::data_source::{DataSourceConfig, LulutongSource, redact_url};
use crate::http_client;
use crate::lulutong_update::{RemoteInfo, parse_remote_info};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ProbeKind {
    Version,
    Data,
    Temp,
    Package,
}

impl ProbeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Version => "version",
            Self::Data => "data",
            Self::Temp => "temp",
            Self::Package => "package",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UrlProbe {
    pub order: usize,
    pub kind: ProbeKind,
    pub url: String,
    pub status: Option<u16>,
    pub elapsed_ms: u64,
    pub bytes: Option<u64>,
    pub error: Option<String>,
}

impl UrlProbe {
    pub fn ok(&self) -> bool {
        self.error.is_none()
            && self
                .status
                .is_some_and(|status| (200..300).contains(&status))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ProbeTarget {
    kind: ProbeKind,
    url: String,
}

/// 探测整个配置；没有路路通或完整包段时返回空列表。
pub async fn check_config(config: &DataSourceConfig) -> Vec<UrlProbe> {
    let mut probes = Vec::new();
    let mut seen = BTreeSet::new();
    let remote = match &config.lulutong {
        Some(lulutong) => {
            let (probe, remote) =
                probe_version(lulutong.version_url.as_str(), probes.len() + 1).await;
            probes.push(probe);
            seen.insert(lulutong.version_url.clone());
            remote
        }
        None => None,
    };
    for target in remaining_targets(config, remote.as_ref()) {
        if !seen.insert(target.url.clone()) {
            continue;
        }
        let probe = match target.kind {
            ProbeKind::Data | ProbeKind::Temp | ProbeKind::Package => {
                probe_download(&target.url, target.kind, probes.len() + 1).await
            }
            ProbeKind::Version => probe_version(&target.url, probes.len() + 1).await.0,
        };
        probes.push(probe);
    }
    probes
}

/// 版本之后的探测顺序：优先远端下发的镜像，再补配置里的回退地址与完整包。
fn remaining_targets(config: &DataSourceConfig, remote: Option<&RemoteInfo>) -> Vec<ProbeTarget> {
    let mut targets = Vec::new();
    let mut seen = BTreeSet::new();
    let mut push = |kind: ProbeKind, url: &str| {
        if seen.insert(url.to_string()) {
            targets.push(ProbeTarget {
                kind,
                url: url.to_string(),
            });
        }
    };
    if let Some(lulutong) = &config.lulutong {
        push_lulutong_urls(&mut push, lulutong, remote);
    }
    if let Some(package) = &config.package {
        push(ProbeKind::Package, &package.url);
        for mirror in &package.mirrors {
            push(ProbeKind::Package, mirror);
        }
    }
    targets
}

fn push_lulutong_urls(
    push: &mut impl FnMut(ProbeKind, &str),
    lulutong: &LulutongSource,
    remote: Option<&RemoteInfo>,
) {
    if let Some(info) = remote {
        for url in &info.data_urls {
            push(ProbeKind::Data, url);
        }
        for url in &info.temp_urls {
            push(ProbeKind::Temp, url);
        }
    }
    for url in &lulutong.data_urls {
        push(ProbeKind::Data, url);
    }
}

async fn probe_version(url: &str, order: usize) -> (UrlProbe, Option<RemoteInfo>) {
    let started = Instant::now();
    let display = redact_url(url);
    match http_client::shared_async()
        .get(url)
        .timeout(REQUEST_TIMEOUT)
        .send()
        .await
    {
        Ok(response) => {
            let status = response.status();
            match response.text().await {
                Ok(text) => {
                    let probe = UrlProbe {
                        order,
                        kind: ProbeKind::Version,
                        url: display,
                        status: Some(status.as_u16()),
                        elapsed_ms: elapsed_ms(started),
                        bytes: Some(text.len() as u64),
                        error: (!status.is_success()).then(|| format!("HTTP {status}")),
                    };
                    let remote = status
                        .is_success()
                        .then(|| parse_remote_info(&text))
                        .filter(|info| !info.data_urls.is_empty() || !info.temp_urls.is_empty());
                    (probe, remote)
                }
                Err(error) => (
                    failed_probe(
                        order,
                        ProbeKind::Version,
                        display,
                        Some(status.as_u16()),
                        started,
                        format!("读取响应失败：{error}"),
                    ),
                    None,
                ),
            }
        }
        Err(error) => (
            failed_probe(
                order,
                ProbeKind::Version,
                display,
                None,
                started,
                format!("请求失败：{}", error.without_url()),
            ),
            None,
        ),
    }
}

async fn probe_download(url: &str, kind: ProbeKind, order: usize) -> UrlProbe {
    let started = Instant::now();
    let display = redact_url(url);
    match http_client::shared_async()
        .get(url)
        .timeout(REQUEST_TIMEOUT)
        .header(reqwest::header::RANGE, "bytes=0-0")
        .send()
        .await
    {
        Ok(response) => {
            let status = response.status();
            let bytes =
                content_range_total(response.headers()).or_else(|| response.content_length());
            drop(response);
            UrlProbe {
                order,
                kind,
                url: display,
                status: Some(status.as_u16()),
                elapsed_ms: elapsed_ms(started),
                bytes,
                error: (!status.is_success()).then(|| format!("HTTP {status}")),
            }
        }
        Err(error) => failed_probe(
            order,
            kind,
            display,
            None,
            started,
            format!("请求失败：{}", error.without_url()),
        ),
    }
}

fn failed_probe(
    order: usize,
    kind: ProbeKind,
    url: String,
    status: Option<u16>,
    started: Instant,
    error: String,
) -> UrlProbe {
    UrlProbe {
        order,
        kind,
        url,
        status,
        elapsed_ms: elapsed_ms(started),
        bytes: None,
        error: Some(error),
    }
}

fn elapsed_ms(started: Instant) -> u64 {
    started.elapsed().as_millis().try_into().unwrap_or(u64::MAX)
}

/// 从 `Content-Range: bytes 0-0/12345` 解析总大小。
fn content_range_total(headers: &reqwest::header::HeaderMap) -> Option<u64> {
    let value = headers.get(reqwest::header::CONTENT_RANGE)?.to_str().ok()?;
    let (_, total) = value.rsplit_once('/')?;
    total.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_source::{DataSourceConfig, LulutongSource, PackageSource};

    fn config(
        lulutong: Option<LulutongSource>,
        package: Option<PackageSource>,
    ) -> DataSourceConfig {
        DataSourceConfig {
            schema: 2,
            origins: Default::default(),
            lulutong,
            package,
        }
    }

    #[test]
    fn keeps_remote_first_then_fallbacks_without_duplicates() {
        let lulutong = LulutongSource {
            version_url: "https://example.test/android.ver".to_string(),
            data_urls: vec![
                "https://fallback.test/an.db".to_string(),
                "https://shared.test/an.db".to_string(),
            ],
            sha256: None,
        };
        let remote = RemoteInfo {
            data: "20261205".to_string(),
            temp: String::new(),
            data_urls: vec![
                "https://shared.test/an.db".to_string(),
                "https://first.test/an.db".to_string(),
            ],
            temp_urls: vec!["https://temp.test/t.db".to_string()],
        };
        let targets = remaining_targets(&config(Some(lulutong), None), Some(&remote));
        let pairs: Vec<(&str, &str)> = targets
            .iter()
            .map(|target| (target.kind.as_str(), target.url.as_str()))
            .collect();
        assert_eq!(
            pairs,
            vec![
                ("data", "https://shared.test/an.db"),
                ("data", "https://first.test/an.db"),
                ("temp", "https://temp.test/t.db"),
                ("data", "https://fallback.test/an.db"),
            ]
        );
    }

    #[test]
    fn includes_package_urls_after_lulutong() {
        let package = PackageSource {
            url: "https://example.test/package.zip".to_string(),
            sha256: "a".repeat(64),
            mirrors: vec!["https://mirror.test/package.zip".to_string()],
        };
        let targets = remaining_targets(&config(None, Some(package)), None);
        let pairs: Vec<(&str, &str)> = targets
            .iter()
            .map(|target| (target.kind.as_str(), target.url.as_str()))
            .collect();
        assert_eq!(
            pairs,
            vec![
                ("package", "https://example.test/package.zip"),
                ("package", "https://mirror.test/package.zip"),
            ]
        );
    }

    #[test]
    fn parses_content_range_total() {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            reqwest::header::CONTENT_RANGE,
            "bytes 0-0/12345".parse().unwrap(),
        );
        assert_eq!(content_range_total(&headers), Some(12345));
        headers.insert(
            reqwest::header::CONTENT_RANGE,
            "bytes 0-0/*".parse().unwrap(),
        );
        assert_eq!(content_range_total(&headers), None);
    }

    #[test]
    fn redacts_paths_in_probe_urls() {
        assert_eq!(
            redact_url("https://example.test/a/b?token=1"),
            "https://example.test/…"
        );
    }
}
