//! 完整数据包来源：下载、SHA-256 校验、解包并调用整包导入。

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::data_source::PackageSource;
use crate::lulutong_update::AsyncUpdateBridge;
use crate::snapshots::{BundleManifest, ImportOptions, PackageImportSummary, import_package};

const MAX_PACKAGE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_EXTRACTED_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_ENTRIES: usize = 20_000;
const PACKAGE_FINGERPRINT_FILE: &str = "数据包指纹.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PackageFingerprint {
    sha256: String,
    source: String,
    recorded_at: String,
}

fn fingerprint_path(data_dir: &Path) -> PathBuf {
    data_dir
        .parent()
        .unwrap_or(data_dir)
        .join(PACKAGE_FINGERPRINT_FILE)
}

async fn read_fingerprint(data_dir: &Path) -> Option<PackageFingerprint> {
    let text = tokio::fs::read_to_string(fingerprint_path(data_dir))
        .await
        .ok()?;
    serde_json::from_str(&text).ok()
}

async fn write_fingerprint(
    data_dir: &Path,
    fingerprint: &PackageFingerprint,
) -> Result<(), String> {
    let path = fingerprint_path(data_dir);
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|error| format!("创建数据包指纹目录失败：{error}"))?;
    }
    let text = serde_json::to_string_pretty(fingerprint)
        .map_err(|error| format!("序列化数据包指纹失败：{error}"))?;
    tokio::fs::write(&path, text.as_bytes())
        .await
        .map_err(|error| format!("写入数据包指纹失败：{error}"))
}

/// 下载并导入完整数据包，返回导入摘要。
pub async fn install_package_source_async<B: AsyncUpdateBridge + ?Sized>(
    bridge: &B,
    cache_root: &Path,
    data_dir: &Path,
    source: &PackageSource,
    log: &(dyn Fn(&str) + Send + Sync),
) -> Result<PackageImportSummary, String> {
    let PackageSource { url: package } = source;
    tokio::fs::create_dir_all(cache_root)
        .await
        .map_err(|error| format!("创建缓存目录失败：{error}"))?;

    let zip = cache_root.join("yizhuan-package.zip");
    let _ = tokio::fs::remove_file(&zip).await;
    log("正在下载完整数据包 ...");
    if let Err(error) = bridge.download(package, &zip).await {
        let _ = tokio::fs::remove_file(&zip).await;
        return Err(format!("完整数据包下载失败，请检查数据源后重试：{error}"));
    }
    let size = tokio::fs::metadata(&zip)
        .await
        .map(|metadata| metadata.len())
        .unwrap_or(0);
    if size == 0 {
        let _ = tokio::fs::remove_file(&zip).await;
        return Err("完整数据包下载失败：没有生成文件".to_string());
    }
    if size > MAX_PACKAGE_BYTES {
        let _ = tokio::fs::remove_file(&zip).await;
        return Err(format!(
            "完整数据包超过 {} MB，已中止",
            MAX_PACKAGE_BYTES / 1024 / 1024
        ));
    }
    let actual = sha256_file_async(zip.clone()).await?;
    let previous = read_fingerprint(data_dir).await;
    match previous.as_ref() {
        Some(previous) if !previous.sha256.eq_ignore_ascii_case(&actual) => {
            log(&format!(
                "注意：完整数据包内容与上次导入不同（上次 {}，本次 {actual}）。如果这不是你选择的来源更新，请停止使用。",
                previous.sha256
            ));
        }
        Some(_) => log(&format!("完整数据包 SHA-256 未变化：{actual}")),
        None => log(&format!(
            "完整数据包 SHA-256：{actual}（首次导入，将记录本机指纹）"
        )),
    }

    log("数据包已下载，正在解包 ...");
    let (extract_root, package_root) = match extract_package(&zip, cache_root).await {
        Ok(found) => found,
        Err(error) => {
            let _ = tokio::fs::remove_file(&zip).await;
            return Err(error);
        }
    };
    log("正在导入完整数据包 ...");
    let summary = import_package(&package_root, data_dir, ImportOptions { force: true })
        .await
        .map_err(|error| format!("导入完整数据包失败：{error:#}"));
    let _ = tokio::fs::remove_dir_all(&extract_root).await;
    let _ = tokio::fs::remove_file(&zip).await;
    let summary = summary?;
    let fingerprint = PackageFingerprint {
        sha256: actual,
        source: package.clone(),
        recorded_at: jiff::Timestamp::now().to_string(),
    };
    if let Err(error) = write_fingerprint(data_dir, &fingerprint).await {
        log(&format!("警告：数据包指纹未保存：{error}"));
    }
    log(&format!(
        "已导入完整数据包：服务日 {}，数据版本 {}",
        summary.manifest.service_date, summary.manifest.data_version
    ));
    Ok(summary)
}

/// 导入本地 zip 数据包；成功后整体替换本机数据目录。
pub async fn import_package_zip(
    zip_path: &Path,
    cache_root: &Path,
    data_dir: &Path,
) -> Result<PackageImportSummary, String> {
    import_package_zip_with_log(zip_path, cache_root, data_dir, &|_line| {}).await
}

/// 导入本地 zip 数据包，并把解包与导入阶段交给调用方展示。
pub async fn import_package_zip_with_log(
    zip_path: &Path,
    cache_root: &Path,
    data_dir: &Path,
    log: &(dyn Fn(&str) + Send + Sync),
) -> Result<PackageImportSummary, String> {
    log("正在解包并校验数据包 ...");
    let (extract_root, package_root) = extract_package(zip_path, cache_root).await?;
    log("正在导入数据包 ...");
    let summary = import_package(&package_root, data_dir, ImportOptions { force: true }).await;
    let _ = tokio::fs::remove_dir_all(&extract_root).await;
    let summary = summary.map_err(|error| format!("导入完整数据包失败：{error:#}"))?;
    log(&format!(
        "已导入数据包：服务日 {}，数据版本 {}",
        summary.manifest.service_date, summary.manifest.data_version
    ));
    Ok(summary)
}

/// 只读取 zip 内的清单，供导入前确认服务日与版本；不写入数据目录。
pub async fn inspect_package_zip(
    zip_path: &Path,
    cache_root: &Path,
) -> Result<BundleManifest, String> {
    let (extract_root, package_root) = extract_package(zip_path, cache_root).await?;
    let manifest_path = if package_root.join("state").join("manifest.json").is_file() {
        package_root.join("state").join("manifest.json")
    } else {
        package_root.join("manifest.json")
    };
    let bytes = tokio::fs::read(&manifest_path).await;
    let _ = tokio::fs::remove_dir_all(&extract_root).await;
    let bytes = bytes.map_err(|error| format!("读取数据包清单失败：{error}"))?;
    serde_json::from_slice(&bytes).map_err(|error| format!("解析数据包清单失败：{error}"))
}

/// 解包到缓存目录并定位包根；失败时清理临时目录。
async fn extract_package(zip_path: &Path, cache_root: &Path) -> Result<(PathBuf, PathBuf), String> {
    let size = tokio::fs::metadata(zip_path)
        .await
        .map_err(|error| format!("读取数据包失败：{}：{error}", zip_path.display()))?
        .len();
    if size == 0 {
        return Err("数据包为空".to_string());
    }
    if size > MAX_PACKAGE_BYTES {
        return Err(format!("数据包超过 {} MB", MAX_PACKAGE_BYTES / 1024 / 1024));
    }
    tokio::fs::create_dir_all(cache_root)
        .await
        .map_err(|error| format!("创建缓存目录失败：{error}"))?;
    let extract_root = cache_root.join(format!(
        "_yizhuan_package_{}_{}",
        std::process::id(),
        jiff::Timestamp::now().as_millisecond()
    ));
    let _ = tokio::fs::remove_dir_all(&extract_root).await;
    tokio::fs::create_dir_all(&extract_root)
        .await
        .map_err(|error| format!("创建临时解包目录失败：{error}"))?;
    let zip_owned = zip_path.to_path_buf();
    let root_owned = extract_root.clone();
    let extracted = tokio::task::spawn_blocking(move || extract_zip(&zip_owned, &root_owned)).await;
    let failed = match extracted {
        Ok(Ok(())) => None,
        Ok(Err(error)) => Some(error),
        Err(error) => Some(format!("解包任务失败：{error}")),
    };
    if let Some(error) = failed {
        let _ = tokio::fs::remove_dir_all(&extract_root).await;
        return Err(error);
    }
    match find_package_root(&extract_root) {
        Some(package_root) => Ok((extract_root, package_root)),
        None => {
            let _ = tokio::fs::remove_dir_all(&extract_root).await;
            Err("数据包中没有找到 state/manifest.json".to_string())
        }
    }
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

    #[tokio::test]
    async fn imports_local_zip_and_reports_manifest() {
        let root = test_root("zip-import");
        let zip_path = build_package_zip(&root).await;
        let data_dir = root.join("target");
        let logs = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = logs.clone();

        let summary =
            import_package_zip_with_log(&zip_path, &root.join("cache"), &data_dir, &move |line| {
                sink.lock().unwrap().push(line.to_string())
            })
            .await
            .unwrap();

        assert_eq!(summary.manifest.service_date, PACKAGE_DATE);
        assert!(data_dir.join("snapshots.db").is_file());
        let logs = logs.lock().unwrap();
        assert!(logs.iter().any(|line| line.contains("解包")));
        assert!(logs.iter().any(|line| line.contains("导入数据包")));
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn inspect_reads_manifest_without_touching_data() {
        let root = test_root("zip-inspect");
        let zip_path = build_package_zip(&root).await;
        let data_dir = root.join("target");
        fs::create_dir_all(&data_dir).unwrap();
        fs::write(data_dir.join("sentinel.txt"), b"keep").unwrap();

        let manifest = inspect_package_zip(&zip_path, &root.join("cache"))
            .await
            .unwrap();

        assert_eq!(manifest.service_date, PACKAGE_DATE);
        assert!(!data_dir.join("snapshots.db").exists());
        assert_eq!(
            fs::read_to_string(data_dir.join("sentinel.txt")).unwrap(),
            "keep"
        );
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn rejects_zip_without_manifest() {
        let root = test_root("zip-no-manifest");
        fs::create_dir_all(&root).unwrap();
        let zip_path = root.join("data.zip");
        let file = File::create(&zip_path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        writer
            .start_file("readme.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"not a package").unwrap();
        writer.finish().unwrap();

        let error = import_package_zip(&zip_path, &root.join("cache"), &root.join("target"))
            .await
            .unwrap_err();

        assert!(error.contains("state/manifest.json"), "{error}");
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn broken_zip_keeps_existing_data_queryable() {
        let root = test_root("zip-broken");
        let zip_path = build_package_zip(&root).await;
        let data_dir = root.join("target");
        import_package_zip(&zip_path, &root.join("cache"), &data_dir)
            .await
            .unwrap();

        let broken = root.join("broken.zip");
        fs::write(&broken, b"not a zip at all").unwrap();
        let error = import_package_zip(&broken, &root.join("cache"), &data_dir)
            .await
            .unwrap_err();
        assert!(error.contains("读取数据包失败"), "{error}");

        let conn = crate::snapshots::open_snapshots_db(&data_dir.join("snapshots.db")).unwrap();
        let service_date: String = conn
            .query_row("SELECT MAX(service_date) FROM dated_snapshot", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(service_date, PACKAGE_DATE);
        let _ = fs::remove_dir_all(root);
    }

    const PACKAGE_DATE: &str = "2026-12-01";

    /// 用快照库导出一个种子包，再打成 `state/` 开头的 zip。
    async fn build_package_zip(root: &Path) -> PathBuf {
        let db = root.join("source").join("snapshots.db");
        fs::create_dir_all(db.parent().unwrap()).unwrap();
        seed_source_db(&db);
        let package = root.join("package");
        crate::snapshots::export_bundle(
            &db,
            crate::snapshots::ExportOptions {
                profile: crate::snapshots::BundleKind::Seed,
                service_date: PACKAGE_DATE.to_string(),
                data_dir: PathBuf::new(),
                out: package.clone(),
                force: true,
                base: None,
                with_base: false,
            },
        )
        .await
        .unwrap();

        let zip_path = root.join("package.zip");
        let file = File::create(&zip_path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let mut entries: Vec<PathBuf> = fs::read_dir(&package)
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .collect();
        entries.sort();
        for entry in entries {
            let name = entry.file_name().unwrap().to_string_lossy().into_owned();
            writer.start_file(format!("state/{name}"), options).unwrap();
            writer.write_all(&fs::read(&entry).unwrap()).unwrap();
        }
        writer.finish().unwrap();
        zip_path
    }

    fn seed_source_db(path: &Path) {
        let conn = crate::snapshots::open_snapshots_db(path).unwrap();
        conn.execute_batch(
            "INSERT INTO station_identity
               (station_name, telecode, source, updated_at, source_priority)
             VALUES ('甲站', 'JIA', 'test', 0, 20),
                    ('乙站', 'YIY', 'test', 0, 20);",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO dated_snapshot
               (service_date, text, train_count, data_version, fetched_at, source,
                revision, content_hash, station_index_revision)
             VALUES (?1, '', 1, 'v1', '2026-12-01T00:00:00Z', 'test', 2, '', 0)",
            [PACKAGE_DATE],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO train_schedule
               (service_date, train_code, train_no, cancelled, data_version,
                source, source_priority, revision)
             VALUES (?1, 'G1', '24000000G10L', 0, 'v1', 'test', 20, 2)",
            [PACKAGE_DATE],
        )
        .unwrap();
        conn.execute_batch(&format!(
            "INSERT INTO train_stop
               (service_date, train_code, stop_sequence, station_name, station_code,
                arrival_minutes, departure_minutes)
             VALUES ('{PACKAGE_DATE}', 'G1', 0, '甲站', 'JIA', 480, 480),
                    ('{PACKAGE_DATE}', 'G1', 1, '乙站', 'YIY', 600, 600);"
        ))
        .unwrap();
        conn.execute(
            "INSERT INTO train_identity
               (train_code, service_date, train_no, snapshot_revision, checked_at,
                source, source_priority)
             VALUES ('G1', ?1, '24000000G10L', 2, 0, '12306', 100)",
            [PACKAGE_DATE],
        )
        .unwrap();
    }

    fn test_root(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "yizhuan-package-{label}-{}-{}",
            std::process::id(),
            jiff::Timestamp::now().as_millisecond()
        ))
    }
}
