//! 完整数据包来源：下载、SHA-256 校验、解包并调用整包导入。

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::data_source::{DataSourceConfig, validate_sha256};
use crate::lulutong_update::AsyncUpdateBridge;
use crate::snapshots::{ImportOptions, PackageImportSummary, import_package};

const MAX_PACKAGE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_EXTRACTED_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_ENTRIES: usize = 20_000;

/// 下载并导入完整数据包，返回导入摘要。
pub async fn install_package_source_async<B: AsyncUpdateBridge + ?Sized>(
    bridge: &B,
    cache_root: &Path,
    data_dir: &Path,
    source: &DataSourceConfig,
    log: &(dyn Fn(&str) + Send + Sync),
) -> Result<PackageImportSummary, String> {
    let DataSourceConfig::YizhuanPackage {
        package,
        sha256,
        mirrors,
    } = source
    else {
        return Err("当前数据源不是完整数据包".to_string());
    };
    validate_sha256(sha256)?;
    tokio::fs::create_dir_all(cache_root)
        .await
        .map_err(|error| format!("创建缓存目录失败：{error}"))?;

    let zip = cache_root.join("yizhuan-package.zip");
    let _ = tokio::fs::remove_file(&zip).await;
    let mut urls: Vec<&str> = vec![package.as_str()];
    urls.extend(mirrors.iter().map(String::as_str));

    log("正在下载完整数据包 ...");
    let mut downloaded = false;
    for (index, url) in urls.iter().enumerate() {
        match bridge.download(url, &zip).await {
            Ok(()) => {}
            Err(error) => {
                log(&format!("下载失败（来源 {}）：{error}", index + 1));
                continue;
            }
        }
        let size = tokio::fs::metadata(&zip)
            .await
            .map(|metadata| metadata.len())
            .unwrap_or(0);
        if size == 0 {
            log(&format!("下载失败（来源 {}）：没有生成文件", index + 1));
            continue;
        }
        if size > MAX_PACKAGE_BYTES {
            log(&format!(
                "下载失败（来源 {}）：数据包超过 {} MB",
                index + 1,
                MAX_PACKAGE_BYTES / 1024 / 1024
            ));
            let _ = tokio::fs::remove_file(&zip).await;
            continue;
        }
        let actual = match sha256_file_async(zip.clone()).await {
            Ok(actual) => actual,
            Err(error) => {
                log(&format!("校验失败（来源 {}）：{error}", index + 1));
                continue;
            }
        };
        if !actual.eq_ignore_ascii_case(sha256) {
            log(&format!(
                "校验失败（来源 {}）：SHA-256 不匹配，已丢弃",
                index + 1
            ));
            let _ = tokio::fs::remove_file(&zip).await;
            continue;
        }
        downloaded = true;
        break;
    }
    if !downloaded {
        let _ = tokio::fs::remove_file(&zip).await;
        return Err("完整数据包下载或校验失败，请检查数据源后重试".to_string());
    }

    let extract_root = cache_root.join(format!(
        "_yizhuan_package_{}_{}",
        std::process::id(),
        jiff::Timestamp::now().as_millisecond()
    ));
    let _ = tokio::fs::remove_dir_all(&extract_root).await;
    tokio::fs::create_dir_all(&extract_root)
        .await
        .map_err(|error| format!("创建临时解包目录失败：{error}"))?;
    log("数据包校验通过，正在解包 ...");
    let zip_for_extract = zip.clone();
    let root_for_extract = extract_root.clone();
    let extracted =
        tokio::task::spawn_blocking(move || extract_zip(&zip_for_extract, &root_for_extract))
            .await
            .map_err(|error| format!("解包任务失败：{error}"))?;
    if let Err(error) = extracted {
        let _ = tokio::fs::remove_dir_all(&extract_root).await;
        let _ = tokio::fs::remove_file(&zip).await;
        return Err(error);
    }

    let Some(package_root) = find_package_root(&extract_root) else {
        let _ = tokio::fs::remove_dir_all(&extract_root).await;
        let _ = tokio::fs::remove_file(&zip).await;
        return Err("数据包中没有找到 state/manifest.json".to_string());
    };
    log("正在导入完整数据包 ...");
    let summary = import_package(&package_root, data_dir, ImportOptions { force: true })
        .await
        .map_err(|error| format!("导入完整数据包失败：{error}"));
    let _ = tokio::fs::remove_dir_all(&extract_root).await;
    let _ = tokio::fs::remove_file(&zip).await;
    let summary = summary?;
    log(&format!(
        "已导入完整数据包：服务日 {}，数据版本 {}",
        summary.manifest.service_date, summary.manifest.data_version
    ));
    Ok(summary)
}

async fn sha256_file_async(path: PathBuf) -> Result<String, String> {
    tokio::task::spawn_blocking(move || sha256_file(&path))
        .await
        .map_err(|error| format!("校验任务失败：{error}"))?
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file =
        File::open(path).map_err(|error| format!("打开数据包失败：{}：{error}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| format!("读取数据包失败：{error}"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn extract_zip(zip_path: &Path, destination: &Path) -> Result<(), String> {
    let file = File::open(zip_path)
        .map_err(|error| format!("打开数据包失败：{}：{error}", zip_path.display()))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|error| format!("读取数据包失败：{error}"))?;
    if archive.len() > MAX_ENTRIES {
        return Err(format!("数据包条目过多：{}", archive.len()));
    }
    let mut total = 0u64;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| format!("读取数据包条目失败：{error}"))?;
        let name = entry
            .name()
            .map_err(|error| format!("读取数据包条目名失败：{error}"))?
            .to_string();
        let Some(relative) = entry.enclosed_name() else {
            return Err(format!("数据包包含不安全路径：{name}"));
        };
        let target = destination.join(relative);
        if entry.is_dir() {
            fs::create_dir_all(&target)
                .map_err(|error| format!("创建解包目录失败：{name}：{error}"))?;
            continue;
        }
        if !entry.is_file() {
            return Err(format!("数据包包含非普通文件：{name}"));
        }
        let remaining = MAX_EXTRACTED_BYTES.saturating_sub(total);
        if entry.size() > remaining {
            return Err(format!(
                "数据包解压后超过 {} MB",
                MAX_EXTRACTED_BYTES / 1024 / 1024
            ));
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("创建解包目录失败：{name}：{error}"))?;
        }
        let mut output =
            File::create(&target).map_err(|error| format!("创建解包文件失败：{name}：{error}"))?;
        let written = io::copy(&mut (&mut entry).take(remaining + 1), &mut output)
            .map_err(|error| format!("写入解包文件失败：{name}：{error}"))?;
        total = total
            .checked_add(written)
            .ok_or_else(|| "数据包解压后大小溢出".to_string())?;
        if total > MAX_EXTRACTED_BYTES {
            drop(output);
            let _ = fs::remove_file(&target);
            return Err(format!(
                "数据包解压后超过 {} MB",
                MAX_EXTRACTED_BYTES / 1024 / 1024
            ));
        }
    }
    Ok(())
}

fn find_package_root(directory: &Path) -> Option<PathBuf> {
    if is_package_root(directory) {
        return Some(directory.to_path_buf());
    }
    let mut candidates = Vec::new();
    let entries = fs::read_dir(directory).ok()?;
    for entry in entries.flatten() {
        if entry.file_type().ok()?.is_dir() && is_package_root(&entry.path()) {
            candidates.push(entry.path());
        }
    }
    if candidates.len() == 1 {
        candidates.pop()
    } else {
        None
    }
}

fn is_package_root(directory: &Path) -> bool {
    directory.join("state").join("manifest.json").is_file()
        || directory.join("manifest.json").is_file()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn hashes_file_contents() {
        let root = std::env::temp_dir().join(format!(
            "yizhuan-package-hash-{}-{}",
            std::process::id(),
            jiff::Timestamp::now().as_millisecond()
        ));
        fs::create_dir_all(&root).unwrap();
        let path = root.join("a.txt");
        let mut file = File::create(&path).unwrap();
        file.write_all(b"hello").unwrap();
        drop(file);
        assert_eq!(
            sha256_file(&path).unwrap(),
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn finds_wrapped_package_root() {
        let root = std::env::temp_dir().join(format!(
            "yizhuan-package-root-{}-{}",
            std::process::id(),
            jiff::Timestamp::now().as_millisecond()
        ));
        let wrapped = root.join("data-2026-12-06");
        fs::create_dir_all(wrapped.join("state")).unwrap();
        fs::write(wrapped.join("state").join("manifest.json"), "{}").unwrap();
        assert_eq!(find_package_root(&root), Some(wrapped));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn rejects_symlink_entries() {
        let root = test_root("symlink");
        fs::create_dir_all(&root).unwrap();
        let zip_path = root.join("data.zip");
        let file = File::create(&zip_path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        writer
            .add_symlink(
                "linked",
                "../../outside",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
        writer.finish().unwrap();

        let destination = root.join("out");
        fs::create_dir_all(&destination).unwrap();
        let error = extract_zip(&zip_path, &destination).unwrap_err();
        assert!(error.contains("非普通文件"), "{error}");
        assert!(!destination.join("linked").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn rejects_parent_directory_entries() {
        let root = test_root("parent");
        fs::create_dir_all(&root).unwrap();
        let zip_path = root.join("data.zip");
        let file = File::create(&zip_path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        writer
            .start_file("../escape.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"escape").unwrap();
        writer.finish().unwrap();

        let destination = root.join("out");
        fs::create_dir_all(&destination).unwrap();
        let error = extract_zip(&zip_path, &destination).unwrap_err();
        assert!(error.contains("不安全路径"), "{error}");
        assert!(!root.join("escape.txt").exists());
        let _ = fs::remove_dir_all(root);
    }

    fn test_root(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "yizhuan-package-{label}-{}-{}",
            std::process::id(),
            jiff::Timestamp::now().as_millisecond()
        ))
    }
}
