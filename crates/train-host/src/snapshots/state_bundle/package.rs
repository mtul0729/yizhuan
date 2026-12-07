//! 整包导入：`state/` 状态种子加可选的 `base/` 静态参考数据。
//!
//! 整包用于朋友之间私下分享可信数据。导入前完成全部校验，写入临时目录后
//! 再整体替换目标目录，避免留下半成品。

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use super::import::import_bundle;
use super::load::load_bundle;
use super::manifest::BundleManifest;
use crate::manifest::{BASE_DATA_FILES, DATA_MANIFEST_FILE, DataManifest, MANIFEST_DATA_FILES};

/// 整包导入参数。
#[derive(Debug, Clone, Default)]
pub struct ImportOptions {
    /// 目标目录非空时是否覆盖
    pub force: bool,
}

/// 整包导入结果。
#[derive(Debug, Clone)]
pub struct PackageImportSummary {
    pub data_dir: PathBuf,
    pub db: PathBuf,
    pub manifest: BundleManifest,
    pub table_rows: Vec<(String, u64)>,
    pub station_departure_rows: usize,
    pub text_bytes: usize,
    pub base_files: usize,
}

impl From<PackageImportSummary> for super::import::ImportSummary {
    fn from(summary: PackageImportSummary) -> Self {
        Self {
            db: summary.db,
            manifest: summary.manifest,
            table_rows: summary.table_rows,
            station_departure_rows: summary.station_departure_rows,
            text_bytes: summary.text_bytes,
        }
    }
}

struct Layout {
    state_dir: PathBuf,
    base_dir: Option<PathBuf>,
}

/// 把整包导入 `data_dir`。状态包必须自洽，`base/` 若存在则必须与状态包同版本。
pub async fn import_package(
    source: &Path,
    data_dir: &Path,
    options: ImportOptions,
) -> Result<PackageImportSummary> {
    if same_path(data_dir, &crate::data::repo_seed_data_dir()) {
        bail!("拒绝写入仓库种子目录；请用 --data-dir 指定本机数据目录");
    }
    let layout = locate(source).await?;
    let (manifest, _tables) = load_bundle(&layout.state_dir).await?;
    reject_unknown_files(&layout.state_dir, &manifest, layout.state_dir == source).await?;
    let base_files = match &layout.base_dir {
        Some(base_dir) => {
            validate_base(base_dir, &manifest).await?;
            BASE_DATA_FILES.len()
        }
        None => 0,
    };

    let temp = temp_dir(data_dir);
    if tokio::fs::try_exists(&temp).await? {
        tokio::fs::remove_dir_all(&temp).await?;
    }
    tokio::fs::create_dir_all(&temp).await?;
    let result = stage(&layout, &temp).await;
    if let Err(error) = result {
        let _ = tokio::fs::remove_dir_all(&temp).await;
        return Err(error);
    }
    let db = temp.join("snapshots.db");
    let summary = import_bundle(&layout.state_dir, &db).await;
    let summary = match summary {
        Ok(summary) => summary,
        Err(error) => {
            let _ = tokio::fs::remove_dir_all(&temp).await;
            return Err(error);
        }
    };
    if let Err(error) = replace_target(&temp, data_dir, options.force).await {
        let _ = tokio::fs::remove_dir_all(&temp).await;
        return Err(error);
    }

    Ok(PackageImportSummary {
        data_dir: data_dir.to_path_buf(),
        db: data_dir.join("snapshots.db"),
        manifest: summary.manifest,
        table_rows: summary.table_rows,
        station_departure_rows: summary.station_departure_rows,
        text_bytes: summary.text_bytes,
        base_files,
    })
}

async fn locate(source: &Path) -> Result<Layout> {
    if tokio::fs::try_exists(source.join("state").join("manifest.json")).await? {
        return Ok(Layout {
            state_dir: source.join("state"),
            base_dir: existing_dir(&source.join("base")).await,
        });
    }
    if tokio::fs::try_exists(source.join("manifest.json")).await? {
        let sibling_base = source
            .parent()
            .map(|parent| parent.join("base"))
            .filter(|path| path.is_dir());
        return Ok(Layout {
            state_dir: source.to_path_buf(),
            base_dir: match existing_dir(&source.join("base")).await {
                Some(path) => Some(path),
                None => sibling_base,
            },
        });
    }
    bail!(
        "找不到数据包：{} 需要包含 state/manifest.json 或 manifest.json",
        source.display()
    )
}

async fn existing_dir(path: &Path) -> Option<PathBuf> {
    match tokio::fs::metadata(path).await {
        Ok(metadata) if metadata.is_dir() => Some(path.to_path_buf()),
        _ => None,
    }
}

async fn reject_unknown_files(
    state_dir: &Path,
    manifest: &BundleManifest,
    allow_base: bool,
) -> Result<()> {
    let mut allowed: HashSet<&str> = manifest
        .tables
        .iter()
        .map(|table| table.file.as_str())
        .collect();
    allowed.insert(super::MANIFEST_FILE);
    let mut entries = tokio::fs::read_dir(state_dir).await?;
    while let Some(entry) = entries.next_entry().await? {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if allow_base && name == "base" && entry.file_type().await?.is_dir() {
            continue;
        }
        if !allowed.contains(name.as_ref()) {
            bail!("数据包 state/ 含未知文件：{name}");
        }
    }
    Ok(())
}

async fn validate_base(base_dir: &Path, state: &BundleManifest) -> Result<DataManifest> {
    let manifest = crate::manifest::read(base_dir).await?;
    if manifest.data_version != state.data_version {
        bail!(
            "base 数据版本与状态包不一致：{} vs {}",
            manifest.data_version,
            state.data_version
        );
    }
    if manifest.service_date != state.service_date {
        bail!(
            "base 开行日期与状态包不一致：{} vs {}",
            manifest.service_date,
            state.service_date
        );
    }
    let names: HashSet<&str> = manifest
        .files
        .iter()
        .map(|file| file.name.as_str())
        .collect();
    if manifest.files.len() != MANIFEST_DATA_FILES.len()
        || !MANIFEST_DATA_FILES.iter().all(|name| names.contains(name))
    {
        bail!(
            "base/数据清单.json 必须完整列出 {} 个生成文件",
            MANIFEST_DATA_FILES.len()
        );
    }
    for name in BASE_DATA_FILES {
        if !base_dir.join(name).is_file()
            && !crate::manifest::OPTIONAL_BASE_DATA_FILES.contains(&name)
        {
            bail!("数据包 base/ 缺少 {name}");
        }
    }
    let mut entries = tokio::fs::read_dir(base_dir).await?;
    while let Some(entry) = entries.next_entry().await? {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name != DATA_MANIFEST_FILE && !BASE_DATA_FILES.contains(&name.as_ref()) {
            bail!("数据包 base/ 含未知文件：{name}");
        }
    }
    let problems = crate::manifest::verify_against(base_dir, &manifest).await?;
    if !problems.is_empty() {
        bail!("base 数据校验失败：\n{}", problems.join("\n"));
    }
    Ok(manifest)
}

async fn stage(layout: &Layout, temp: &Path) -> Result<()> {
    let Some(base_dir) = &layout.base_dir else {
        return Ok(());
    };
    for name in BASE_DATA_FILES {
        if crate::manifest::OPTIONAL_BASE_DATA_FILES.contains(&name)
            && !base_dir.join(name).is_file()
        {
            continue;
        }
        tokio::fs::copy(base_dir.join(name), temp.join(name))
            .await
            .with_context(|| format!("复制 base/{name} 失败"))?;
    }
    tokio::fs::copy(
        base_dir.join(DATA_MANIFEST_FILE),
        temp.join(DATA_MANIFEST_FILE),
    )
    .await
    .with_context(|| "复制 base/数据清单.json 失败")?;
    Ok(())
}

async fn replace_target(temp: &Path, target: &Path, force: bool) -> Result<()> {
    if tokio::fs::try_exists(target).await? {
        let metadata = tokio::fs::metadata(target).await?;
        if !metadata.is_dir() {
            bail!("目标路径不是目录：{}", target.display());
        }
        let mut entries = tokio::fs::read_dir(target).await?;
        let non_empty = entries.next_entry().await?.is_some();
        if non_empty && !force {
            bail!("目标数据目录非空：{}；加 --force 覆盖", target.display());
        }
        if non_empty {
            let backup = backup_dir(target);
            tokio::fs::rename(target, &backup)
                .await
                .with_context(|| format!("备份原数据目录失败：{}", target.display()))?;
            if let Err(error) = tokio::fs::rename(temp, target).await {
                let _ = tokio::fs::rename(&backup, target).await;
                return Err(error)
                    .with_context(|| format!("替换数据目录失败：{}", target.display()));
            }
            let _ = tokio::fs::remove_dir_all(&backup).await;
            return Ok(());
        }
        tokio::fs::remove_dir(target).await?;
    }
    if let Some(parent) = target.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    tokio::fs::rename(temp, target)
        .await
        .with_context(|| format!("替换数据目录失败：{}", target.display()))?;
    Ok(())
}

fn backup_dir(target: &Path) -> PathBuf {
    target.with_file_name(format!(
        ".{}.bak-{}-{}",
        target
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "data".to_string()),
        std::process::id(),
        jiff::Timestamp::now().as_millisecond()
    ))
}

fn temp_dir(target: &Path) -> PathBuf {
    target.with_file_name(format!(
        ".{}.import-{}-{}",
        target
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "data".to_string()),
        std::process::id(),
        jiff::Timestamp::now().as_millisecond()
    ))
}

fn same_path(left: &Path, right: &Path) -> bool {
    match (left.canonicalize(), right.canonicalize()) {
        (Ok(left), Ok(right)) => left == right,
        _ => left == right,
    }
}
