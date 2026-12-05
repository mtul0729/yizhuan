//! 数据清单：把更新器生成的数据文件绑定到同一个数据版本。
//!
//! 生成、写入与校验都在宿主层完成；`train-core` 不接触文件系统。

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::data::TIMETABLE_FILE;

pub const DATA_MANIFEST_FILE: &str = "数据清单.json";
pub const DATA_MANIFEST_SCHEMA_VERSION: u32 = 1;

/// 更新器生成、并由数据清单校验的文件。
pub const MANIFEST_DATA_FILES: [&str; 5] = [
    "列车时刻表.txt",
    "车次双编号.txt",
    "站台信息.txt",
    "全国火车站列表.txt",
    "火车站经纬度.txt",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestFile {
    pub name: String,
    pub size: u64,
    pub sha256: String,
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
pub fn read_timetable_header(data_dir: &Path) -> Result<TimetableHeader> {
    let path = data_dir.join(TIMETABLE_FILE);
    let text =
        fs::read_to_string(&path).with_context(|| format!("读取时刻表失败：{}", path.display()))?;
    Ok(parse_timetable_header(&text))
}

pub fn parse_timetable_header(text: &str) -> TimetableHeader {
    let mut header = TimetableHeader::default();
    for line in train_core::text::split_lines(text).iter().take(20) {
        let line = line.trim();
        if let Some(value) = line.strip_prefix("离线数据版本：") {
            header.data_version = value.trim().to_string();
        } else if let Some(value) = line.strip_prefix("开行日期：") {
            header.service_date = value.trim().to_string();
        }
    }
    header
}

fn sha256_file(path: &Path) -> Result<String> {
    let file = File::open(path).with_context(|| format!("读取文件失败：{}", path.display()))?;
    let mut reader = BufReader::new(file);
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = reader
            .read(&mut buffer)
            .with_context(|| format!("读取文件失败：{}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

pub fn generate(data_dir: &Path) -> Result<DataManifest> {
    let header = read_timetable_header(data_dir)?;
    if header.data_version.is_empty() {
        bail!("无法生成数据清单：时刻表缺少离线数据版本");
    }
    if header.service_date.is_empty() {
        bail!("无法生成数据清单：时刻表缺少开行日期");
    }

    let mut files = Vec::with_capacity(MANIFEST_DATA_FILES.len());
    for name in MANIFEST_DATA_FILES {
        let path = data_dir.join(name);
        if !path.is_file() {
            bail!("无法生成数据清单：缺少 {name}");
        }
        let size = fs::metadata(&path)
            .with_context(|| format!("读取文件信息失败：{}", path.display()))?
            .len();
        if size == 0 {
            bail!("无法生成数据清单：文件为空 {name}");
        }
        files.push(ManifestFile {
            name: name.to_string(),
            size,
            sha256: sha256_file(&path)?,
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
pub fn write(data_dir: &Path) -> Result<DataManifest> {
    fs::create_dir_all(data_dir)
        .with_context(|| format!("创建数据目录失败：{}", data_dir.display()))?;
    let manifest = generate(data_dir)?;
    let target = data_dir.join(DATA_MANIFEST_FILE);
    let temp = temp_path(&target);
    let result = fs::write(&temp, format_manifest(&manifest)?)
        .with_context(|| format!("写入数据清单失败：{}", temp.display()))
        .and_then(|()| {
            fs::rename(&temp, &target)
                .with_context(|| format!("替换数据清单失败：{}", target.display()))
        });
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result?;
    Ok(manifest)
}

pub fn read(data_dir: &Path) -> Result<DataManifest> {
    let path = data_dir.join(DATA_MANIFEST_FILE);
    let text = fs::read_to_string(&path)
        .with_context(|| format!("缺少 {DATA_MANIFEST_FILE}：{}", data_dir.display()))?;
    let manifest: DataManifest = serde_json::from_str(&text)
        .with_context(|| format!("数据清单不是合法 JSON：{}", path.display()))?;
    if manifest.schema_version != DATA_MANIFEST_SCHEMA_VERSION {
        bail!(
            "数据清单 schemaVersion 不受支持：{}（当前支持 {}）",
            manifest.schema_version,
            DATA_MANIFEST_SCHEMA_VERSION
        );
    }
    Ok(manifest)
}

/// 重新计算文件大小和 SHA-256，报告清单与实际数据的所有差异。
pub fn verify_against(data_dir: &Path, expected: &DataManifest) -> Result<Vec<String>> {
    let actual = generate(data_dir)?;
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
        assert_eq!(header.service_date, "2026/12/05");
    }

    #[test]
    fn writes_and_verifies_manifest() {
        let dir = make_data_dir();
        let manifest = write(&dir).unwrap();
        assert_eq!(manifest.schema_version, DATA_MANIFEST_SCHEMA_VERSION);
        assert!(dir.join(DATA_MANIFEST_FILE).is_file());
        assert!(verify_against(&dir, &manifest).unwrap().is_empty());

        write_file(&dir, "站台信息.txt", "被改动\n");
        let problems = verify_against(&dir, &manifest).unwrap();
        assert!(problems.iter().any(|line| line.contains("SHA-256")));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reports_missing_manifest_files() {
        let dir = make_data_dir();
        let manifest = generate(&dir).unwrap();
        fs::remove_file(dir.join("站台信息.txt")).unwrap();
        assert!(verify_against(&dir, &manifest).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }
}
