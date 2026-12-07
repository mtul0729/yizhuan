//! 数据清单：把更新器生成的数据文件绑定到同一个数据版本。
//!
//! 生成、写入与校验都在宿主层完成；`train-core` 不接触文件系统。

use std::collections::HashMap;
use std::io::BufRead;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, AsyncReadExt};

use crate::data::TIMETABLE_FILE;

pub const DATA_MANIFEST_FILE: &str = "数据清单.json";
pub const DATA_MANIFEST_SCHEMA_VERSION: u32 = 2;

/// 更新器生成、并由数据清单校验的文件。
pub const MANIFEST_DATA_FILES: [&str; 4] = [
    "列车时刻表.txt",
    "车次双编号.txt",
    "站台信息.txt",
    "火车站经纬度.txt",
];

/// 完整数据包 `base/` 中应包含的全部静态参考文件。
pub const BASE_DATA_FILES: [&str; 12] = [
    "列车时刻表.txt",
    "车次双编号.txt",
    "站台信息.txt",
    "火车站经纬度.txt",
    "车站补充.txt",
    "车站排除.txt",
    "同城车站.txt",
    "同城车站-公开知识.txt",
    "同城换乘时间.txt",
    "假同城车站.txt",
    "普速卧铺规则.txt",
    "手动停靠站.txt",
];

/// `base/` 里的可选文件：缺失时按空处理，不阻止导入或导出。
pub const OPTIONAL_BASE_DATA_FILES: [&str; 2] = ["车站补充.txt", "车站排除.txt"];

/// 数据清单里每个生成文件的来源与再分发边界。
///
/// 必须与 `packages/data-manifest/src/dataFiles.ts` 保持一致；生成数据全部
/// 依赖上游或上游派生，因此都不能随公开构建分发。
const MANIFEST_FILE_META: [(&str, &str, &str); 4] = [
    ("列车时刻表.txt", "lulutong", "source-required"),
    ("车次双编号.txt", "lulutong", "source-required"),
    ("站台信息.txt", "lulutong", "source-required"),
    ("火车站经纬度.txt", "computed", "source-required"),
];

fn manifest_file_meta(name: &str) -> Result<(&'static str, &'static str)> {
    MANIFEST_FILE_META
        .iter()
        .find(|(file, _, _)| *file == name)
        .map(|(_, source, distribution)| (*source, *distribution))
        .with_context(|| format!("数据清单缺少文件来源定义：{name}"))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestFile {
    pub name: String,
    pub size: u64,
    pub sha256: String,
    pub source: String,
    pub distribution: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataManifest {
    pub schema_version: u32,
    pub data_version: String,
    pub service_date: String,
    pub generated_at: String,
    pub files: Vec<ManifestFile>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TimetableHeader {
    pub data_version: String,
    pub service_date: String,
}

/// 从时刻表头部读取数据版本与开行日期。
///
/// 时刻表可能有数兆字节，这里只流式读取前 20 行，避免为了表头加载整个文件。
pub async fn read_timetable_header(data_dir: &Path) -> Result<TimetableHeader> {
    let path = data_dir.join(TIMETABLE_FILE);
    let file = tokio::fs::File::open(&path)
        .await
        .with_context(|| format!("读取时刻表失败：{}", path.display()))?;
    let mut lines = tokio::io::BufReader::new(file).lines();
    let mut header = TimetableHeader::default();
    for _ in 0..20 {
        let Some(line) = lines
            .next_line()
            .await
            .with_context(|| format!("读取时刻表失败：{}", path.display()))?
        else {
            break;
        };
        apply_timetable_header_line(&mut header, line.trim());
    }
    Ok(header)
}

/// `read_timetable_header` 的同步版本，供不持有异步运行时的调用方使用。
pub fn read_timetable_header_blocking(data_dir: &Path) -> Result<TimetableHeader> {
    let path = data_dir.join(TIMETABLE_FILE);
    let file = std::fs::File::open(&path)
        .with_context(|| format!("读取时刻表失败：{}", path.display()))?;
    let mut header = TimetableHeader::default();
    for line in std::io::BufReader::new(file).lines().take(20) {
        let line = line.with_context(|| format!("读取时刻表失败：{}", path.display()))?;
        apply_timetable_header_line(&mut header, line.trim());
    }
    Ok(header)
}

pub fn parse_timetable_header(text: &str) -> TimetableHeader {
    let mut header = TimetableHeader::default();
    for line in train_core::text::split_lines(text).iter().take(20) {
        apply_timetable_header_line(&mut header, line.trim());
    }
    header
}

fn apply_timetable_header_line(header: &mut TimetableHeader, line: &str) {
    if let Some(value) = line.strip_prefix("离线数据版本：") {
        header.data_version = value.trim().to_string();
    } else if let Some(value) = line.strip_prefix("开行日期：") {
        // 时刻表用 `YYYY/MM/DD`，清单与状态包统一用 `YYYY-MM-DD`。
        header.service_date = value.trim().replace('/', "-");
    }
}

async fn sha256_file(path: &Path) -> Result<String> {
    let mut reader = tokio::fs::File::open(path)
        .await
        .with_context(|| format!("读取文件失败：{}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = reader
            .read(&mut buffer)
            .await
            .with_context(|| format!("读取文件失败：{}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

pub async fn generate(data_dir: &Path) -> Result<DataManifest> {
    let header = read_timetable_header(data_dir).await?;
    if header.data_version.is_empty() {
        bail!("无法生成数据清单：时刻表缺少离线数据版本");
    }
    if header.service_date.is_empty() {
        bail!("无法生成数据清单：时刻表缺少开行日期");
    }

    let mut files = Vec::with_capacity(MANIFEST_DATA_FILES.len());
    for name in MANIFEST_DATA_FILES {
        let path = data_dir.join(name);
        let metadata = tokio::fs::metadata(&path).await.ok();
        let Some(metadata) = metadata else {
            bail!("无法生成数据清单：缺少 {name}");
        };
        if !metadata.is_file() {
            bail!("无法生成数据清单：缺少 {name}");
        }
        let size = metadata.len();
        if size == 0 {
            bail!("无法生成数据清单：文件为空 {name}");
        }
        let (source, distribution) = manifest_file_meta(name)?;
        files.push(ManifestFile {
            name: name.to_string(),
            size,
            sha256: sha256_file(&path).await?,
            source: source.to_string(),
            distribution: distribution.to_string(),
        });
    }

    Ok(DataManifest {
        schema_version: DATA_MANIFEST_SCHEMA_VERSION,
        data_version: header.data_version,
        service_date: header.service_date,
        generated_at: jiff::Timestamp::now().to_string(),
        files,
    })
}

pub fn format_manifest(manifest: &DataManifest) -> Result<String> {
    Ok(serde_json::to_string_pretty(manifest)? + "\n")
}

/// 先写临时文件再 rename，避免读者看到半截 JSON。
pub async fn write(data_dir: &Path) -> Result<DataManifest> {
    tokio::fs::create_dir_all(data_dir)
        .await
        .with_context(|| format!("创建数据目录失败：{}", data_dir.display()))?;
    let manifest = generate(data_dir).await?;
    let target = data_dir.join(DATA_MANIFEST_FILE);
    let temp = temp_path(&target);
    let result = write_and_replace(&temp, &target, &manifest).await;
    if result.is_err() {
        let _ = tokio::fs::remove_file(&temp).await;
    }
    result?;
    Ok(manifest)
}

async fn write_and_replace(temp: &Path, target: &Path, manifest: &DataManifest) -> Result<()> {
    tokio::fs::write(temp, format_manifest(manifest)?)
        .await
        .with_context(|| format!("写入数据清单失败：{}", temp.display()))?;
    tokio::fs::rename(temp, target)
        .await
        .with_context(|| format!("替换数据清单失败：{}", target.display()))?;
    Ok(())
}

pub async fn read(data_dir: &Path) -> Result<DataManifest> {
    let path = data_dir.join(DATA_MANIFEST_FILE);
    let text = tokio::fs::read_to_string(&path)
        .await
        .with_context(|| format!("缺少 {DATA_MANIFEST_FILE}：{}", data_dir.display()))?;
    let value: serde_json::Value = serde_json::from_str(&text)
        .with_context(|| format!("数据清单不是合法 JSON：{}", path.display()))?;
    let schema_version = value
        .get("schemaVersion")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);
    if schema_version != u64::from(DATA_MANIFEST_SCHEMA_VERSION) {
        bail!(
            "数据清单 schemaVersion 不受支持：{}（当前支持 {}）",
            schema_version,
            DATA_MANIFEST_SCHEMA_VERSION
        );
    }
    let manifest: DataManifest = serde_json::from_value(value)
        .with_context(|| format!("数据清单字段不完整或类型错误：{}", path.display()))?;
    for file in &manifest.files {
        if !matches!(
            file.source.as_str(),
            "manual" | "public-knowledge" | "computed" | "12306" | "lulutong"
        ) {
            bail!("数据清单 {} 的 source 不合法：{}", file.name, file.source);
        }
        if !matches!(file.distribution.as_str(), "public" | "source-required") {
            bail!(
                "数据清单 {} 的 distribution 不合法：{}",
                file.name,
                file.distribution
            );
        }
    }
    Ok(manifest)
}

/// 重新计算文件大小和 SHA-256，报告清单与实际数据的所有差异。
pub async fn verify_against(data_dir: &Path, expected: &DataManifest) -> Result<Vec<String>> {
    let actual = generate(data_dir).await?;
    let mut problems = Vec::new();
    if expected.schema_version != actual.schema_version {
        problems.push(format!(
            "schemaVersion 不一致：{} → {}",
            expected.schema_version, actual.schema_version
        ));
    }
    if expected.data_version != actual.data_version {
        problems.push(format!(
            "dataVersion 不一致：{} → {}",
            expected.data_version, actual.data_version
        ));
    }
    if expected.service_date != actual.service_date {
        problems.push(format!(
            "serviceDate 不一致：{} → {}",
            expected.service_date, actual.service_date
        ));
    }

    let expected_by: HashMap<&str, &ManifestFile> = expected
        .files
        .iter()
        .map(|file| (file.name.as_str(), file))
        .collect();
    let actual_by: HashMap<&str, &ManifestFile> = actual
        .files
        .iter()
        .map(|file| (file.name.as_str(), file))
        .collect();
    for file in &actual.files {
        let Some(expected) = expected_by.get(file.name.as_str()) else {
            problems.push(format!("清单缺少文件记录：{}", file.name));
            continue;
        };
        if expected.size != file.size {
            problems.push(format!(
                "{} 大小不一致：{} → {}",
                file.name, expected.size, file.size
            ));
        }
        if !expected.sha256.eq_ignore_ascii_case(&file.sha256) {
            problems.push(format!("{} SHA-256 不一致", file.name));
        }
        if expected.source != file.source {
            problems.push(format!(
                "{} 来源不一致：{} → {}",
                file.name, expected.source, file.source
            ));
        }
        if expected.distribution != file.distribution {
            problems.push(format!(
                "{} 分发边界不一致：{} → {}",
                file.name, expected.distribution, file.distribution
            ));
        }
    }
    for file in &expected.files {
        if !actual_by.contains_key(file.name.as_str()) {
            problems.push(format!("清单记录了不存在的文件：{}", file.name));
        }
    }
    Ok(problems)
}

fn temp_path(target: &Path) -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_nanos())
        .unwrap_or_default();
    PathBuf::from(format!(
        "{}.tmp-{}-{stamp}",
        target.display(),
        std::process::id()
    ))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn write_file(dir: &Path, name: &str, text: &str) {
        fs::write(dir.join(name), text).unwrap();
    }

    fn make_data_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "yizhuan-manifest-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        write_file(
            &dir,
            TIMETABLE_FILE,
            "离线数据版本：20260101\n开行日期：2026/01/01\n共计1趟\n",
        );
        for name in MANIFEST_DATA_FILES.iter().skip(1) {
            write_file(&dir, name, "内容\n");
        }
        dir
    }

    #[test]
    fn parses_timetable_header() {
        let header =
            parse_timetable_header("\u{feff}离线数据版本：20261205\r\n开行日期：2026/12/05\r\n");
        assert_eq!(header.data_version, "20261205");
        assert_eq!(header.service_date, "2026-12-05");
    }

    #[tokio::test]
    async fn writes_and_verifies_manifest() {
        let dir = make_data_dir();
        let manifest = write(&dir).await.unwrap();
        assert_eq!(manifest.schema_version, DATA_MANIFEST_SCHEMA_VERSION);
        assert_eq!(
            manifest
                .files
                .iter()
                .find(|file| file.name == TIMETABLE_FILE)
                .map(|file| (file.source.as_str(), file.distribution.as_str())),
            Some(("lulutong", "source-required"))
        );
        assert!(dir.join(DATA_MANIFEST_FILE).is_file());
        assert!(verify_against(&dir, &manifest).await.unwrap().is_empty());

        write_file(&dir, "站台信息.txt", "被改动\n");
        let problems = verify_against(&dir, &manifest).await.unwrap();
        assert!(problems.iter().any(|line| line.contains("SHA-256")));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn reports_missing_manifest_files() {
        let dir = make_data_dir();
        let manifest = generate(&dir).await.unwrap();
        fs::remove_file(dir.join("站台信息.txt")).unwrap();
        assert!(verify_against(&dir, &manifest).await.is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn reports_unsupported_schema_instead_of_invalid_json() {
        let dir = make_data_dir();
        write_file(
            &dir,
            DATA_MANIFEST_FILE,
            r#"{"schemaVersion":1,"dataVersion":"20260101","serviceDate":"2026-01-01","generatedAt":"","files":[]}"#,
        );
        let error = read(&dir).await.unwrap_err().to_string();
        assert!(error.contains("schemaVersion 不受支持"), "{error}");
        fs::remove_dir_all(&dir).unwrap();
    }
}
