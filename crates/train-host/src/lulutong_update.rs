//! 路路通离线数据物化：版本检查、下载、解包与快照暂存。
//!
//! 网络与文件访问留在 CLI 外壳；核心只负责离线包解析与暂存提交。

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use jiff::civil::Date;
use sha2::{Digest, Sha256};
use train_core::lulutong::{
    build_timetable_text, count_timetable_file_trains, is_newer_version, mark_cancelled,
    parse_all_buckets, read_cancellations, read_index_file, read_rule_file,
};
use train_core::{
    RunStatus, ServiceStatusRecord, SnapshotMaterializer, SnapshotWriteOptions,
    StagedSnapshotCommit, TimetableRecord, UpdateFailure, UpdateOutcome,
    service_status_source_priority,
};

use crate::blocking::{BlockingBridge, run as blocking_run};
use crate::data_source::{self, PreferredUpdate};
use crate::http_client;

use crate::lulutong_main_data::{MainDataUpdate, write_main_data};
use crate::temp_supplement_runner::{
    AsyncNetworkTempSupplementPort, AsyncTempSupplementPort, NetworkTempSupplementPort,
    TempSupplementPort, supplement_temporary_trains, supplement_temporary_trains_async,
};

/// 上游来源由维护者通过环境变量提供；公开仓库不分发具体地址。
pub const VERSION_URL_ENV: &str = crate::data_source::LULUTONG_VERSION_URL_ENV;
pub const DATA_URLS_ENV: &str = crate::data_source::LULUTONG_DATA_URLS_ENV;
pub use crate::data_source::SOURCE_HINT;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// 单个离线数据包允许的最大字节数；超过即中止并删除暂存文件，避免异常响应写满磁盘。
pub const MAX_DOWNLOAD_BYTES: u64 = 512 * 1024 * 1024;

pub fn configured_version_url() -> Option<String> {
    std::env::var(VERSION_URL_ENV)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

pub fn configured_data_urls() -> Vec<String> {
    std::env::var(DATA_URLS_ENV)
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .collect()
}

type LogSink = Arc<Mutex<dyn FnMut(&str) + Send>>;

fn emit_log(log: &LogSink, line: &str) {
    log.lock().unwrap()(line);
}

/// 物化模式：`Snapshot` 只写日期快照，`All` 同时重写主数据文件。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateMode {
    Snapshot,
    All,
}

/// 远端版本文件解析结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemoteInfo {
    pub data: String,
    pub temp: String,
    pub data_urls: Vec<String>,
    pub temp_urls: Vec<String>,
}

/// 网络取数接口；测试可注入本地响应，避免访问外网。
pub trait UpdateBridge {
    fn fetch_text(&mut self, url: &str) -> Result<String, String>;
    fn download(&mut self, url: &str, target: &Path) -> Result<DownloadReceipt, String>;
}

/// 更新预取的异步网络接口；版本检查与数据包下载不再占用阻塞池。
#[async_trait]
pub trait AsyncUpdateBridge: Send + Sync {
    async fn fetch_text(&self, url: &str) -> Result<String, String>;
    async fn download(&self, url: &str, target: &Path) -> Result<DownloadReceipt, String>;
}

/// 一次下载的结果：HTTP 状态与写入字节数，供更新日志记录镜像质量。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DownloadReceipt {
    pub status: u16,
    pub bytes: u64,
}

/// 真实网络桥：版本请求与数据包下载都使用 30 秒超时。
pub struct NetworkBridge;

impl UpdateBridge for NetworkBridge {
    fn fetch_text(&mut self, url: &str) -> Result<String, String> {
        let response = http_client::shared()
            .get(url)
            .timeout(REQUEST_TIMEOUT)
            .send()
            .map_err(|error| format!("请求失败：{}", error.without_url()))?;
        response
            .text()
            .map(|text| text.trim_start_matches('\u{feff}').to_string())
            .map_err(|error| format!("读取响应失败：{}", error.without_url()))
    }

    fn download(&mut self, url: &str, target: &Path) -> Result<DownloadReceipt, String> {
        let mut response = http_client::shared()
            .get(url)
            .timeout(REQUEST_TIMEOUT)
            .send()
            .map_err(|error| format!("下载失败：{}", error.without_url()))?;
        let status = response.status();
        if !status.is_success() {
            return Err(format!("下载失败：HTTP {status}"));
        }
        if let Some(expected) = response
            .content_length()
            .filter(|bytes| *bytes > MAX_DOWNLOAD_BYTES)
        {
            return Err(format!(
                "下载超过上限：{expected} 字节，上限 {MAX_DOWNLOAD_BYTES} 字节"
            ));
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|error| format!("创建缓存目录失败：{error}"))?;
        }
        let bytes = write_download_limited(&mut response, target, MAX_DOWNLOAD_BYTES)?;
        Ok(DownloadReceipt {
            status: status.as_u16(),
            bytes,
        })
    }
}

pub struct AsyncNetworkBridge;

#[async_trait]
impl AsyncUpdateBridge for AsyncNetworkBridge {
    async fn fetch_text(&self, url: &str) -> Result<String, String> {
        let response = http_client::shared_async()
            .get(url)
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await
            .map_err(|error| format!("请求失败：{}", error.without_url()))?;
        response
            .text()
            .await
            .map(|text| text.trim_start_matches('\u{feff}').to_string())
            .map_err(|error| format!("读取响应失败：{}", error.without_url()))
    }

    async fn download(&self, url: &str, target: &Path) -> Result<DownloadReceipt, String> {
        let response = http_client::shared_async()
            .get(url)
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await
            .map_err(|error| format!("下载失败：{}", error.without_url()))?;
        let status = response.status();
        if !status.is_success() {
            return Err(format!("下载失败：HTTP {status}"));
        }
        if let Some(expected) = response
            .content_length()
            .filter(|bytes| *bytes > MAX_DOWNLOAD_BYTES)
        {
            return Err(format!(
                "下载超过上限：{expected} 字节，上限 {MAX_DOWNLOAD_BYTES} 字节"
            ));
        }
        if let Some(parent) = target.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|error| format!("创建缓存目录失败：{error}"))?;
        }
        let mut file = tokio::fs::File::create(target)
            .await
            .map_err(|error| format!("创建下载文件失败：{error}"))?;
        match write_response_limited(response, &mut file, MAX_DOWNLOAD_BYTES).await {
            Ok(bytes) => Ok(DownloadReceipt {
                status: status.as_u16(),
                bytes,
            }),
            Err(error) => {
                drop(file);
                let _ = tokio::fs::remove_file(target).await;
                Err(error)
            }
        }
    }
}

/// 把响应体写入目标文件；超过上限或写入失败时删除暂存文件。
fn write_download_limited<R: Read>(
    reader: &mut R,
    target: &Path,
    limit: u64,
) -> Result<u64, String> {
    let mut file = File::create(target).map_err(|error| format!("创建下载文件失败：{error}"))?;
    match copy_limited(reader, &mut file, limit) {
        Ok(bytes) => Ok(bytes),
        Err(error) => {
            drop(file);
            let _ = fs::remove_file(target);
            Err(error)
        }
    }
}

fn copy_limited<R: Read, W: Write>(
    reader: &mut R,
    writer: &mut W,
    limit: u64,
) -> Result<u64, String> {
    let mut buffer = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(|error| format!("读取下载响应失败：{error}"))?;
        if read == 0 {
            return Ok(total);
        }
        total += read as u64;
        if total > limit {
            return Err(format!("下载超过上限：{total} 字节，上限 {limit} 字节"));
        }
        writer
            .write_all(&buffer[..read])
            .map_err(|error| format!("写入下载文件失败：{error}"))?;
    }
}

async fn write_response_limited(
    mut response: reqwest::Response,
    file: &mut tokio::fs::File,
    limit: u64,
) -> Result<u64, String> {
    use tokio::io::AsyncWriteExt;
    let mut total = 0u64;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| format!("读取下载响应失败：{error}"))?
    {
        total += chunk.len() as u64;
        if total > limit {
            return Err(format!("下载超过上限：{total} 字节，上限 {limit} 字节"));
        }
        file.write_all(&chunk)
            .await
            .map_err(|error| format!("写入下载文件失败：{error}"))?;
    }
    Ok(total)
}

/// 计算文件 SHA-256；与 `package_update` 的整包校验保持同一算法。
fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = File::open(path)
        .map_err(|error| format!("打开下载文件失败：{}：{error}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| format!("读取下载文件失败：{error}"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

async fn sha256_file_async(path: PathBuf) -> Result<String, String> {
    let task = tokio::task::spawn_blocking(move || sha256_file(&path));
    task.await
        .map_err(|error| format!("计算哈希任务失败：{error}"))?
}

/// 有配置时要求匹配；没配置时返回实际哈希供日志记录。
fn hash_verdict(expected: Option<&str>, actual: &str) -> Result<String, String> {
    match expected {
        Some(expected) if expected.eq_ignore_ascii_case(actual) => {
            Ok(format!("SHA-256 匹配（{actual}）"))
        }
        Some(expected) => Err(format!("SHA-256 不匹配：期望 {expected}，实际 {actual}")),
        None => Ok(format!("SHA-256 {actual}（未配置校验值）")),
    }
}

/// 异步预取结果：远端版本与（需要解包时的）本地 zip 路径。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedUpdate {
    pub remote_version: String,
    pub temp_version: String,
    pub zip: Option<PathBuf>,
}

/// 先检查远端版本，必要时把数据包下载到缓存；解包与解析仍由调用方完成。
pub async fn prepare_update_async<B: AsyncUpdateBridge>(
    bridge: &B,
    cache_root: &Path,
    data_dir: &Path,
    log: &(dyn Fn(&str) + Send + Sync),
) -> Result<PreparedUpdate, String> {
    let source = data_source::resolve_async(bridge, data_dir).await?;
    match source.config.preferred_update() {
        Some(PreferredUpdate::Lulutong(lulutong)) => {
            prepare_update_with_source_async(
                bridge,
                cache_root,
                &lulutong.version_url,
                &lulutong.data_urls,
                lulutong.sha256.as_deref(),
                log,
            )
            .await
        }
        Some(PreferredUpdate::Package(_)) => {
            Err("当前数据源是完整数据包，请使用一键更新或导入数据包。".to_string())
        }
        None => Err("数据源没有可用的更新来源".to_string()),
    }
}

pub async fn prepare_update_with_source_async<B: AsyncUpdateBridge + ?Sized>(
    bridge: &B,
    cache_root: &Path,
    version_url: &str,
    fallback_urls: &[String],
    expected_sha256: Option<&str>,
    log: &(dyn Fn(&str) + Send + Sync),
) -> Result<PreparedUpdate, String> {
    tokio::fs::create_dir_all(cache_root)
        .await
        .map_err(|error| format!("创建缓存目录失败：{error}"))?;
    log("正在检查路路通数据版本 ...");
    let text = bridge.fetch_text(version_url).await.unwrap_or_default();
    let info = parse_remote_info(&text);
    let remote_version = info.data.clone();
    if remote_version.is_empty() {
        return Err("无法获取远端数据版本号".to_string());
    }
    log(&format!(
        "远端数据版本：{remote_version}{}",
        if info.temp.is_empty() {
            String::new()
        } else {
            format!("，临客版本：{}", info.temp)
        }
    ));
    let runtime = cache_root.join("runtime");
    let local_version = read_text_trim_async(&runtime.join("ver.txt")).await;
    let runtime_ok = tokio::fs::try_exists(runtime.join("t_i"))
        .await
        .unwrap_or(false)
        && tokio::fs::try_exists(runtime.join("s_i"))
            .await
            .unwrap_or(false)
        && tokio::fs::try_exists(runtime.join("t_rule"))
            .await
            .unwrap_or(false);
    if runtime_ok && !is_newer_version(&remote_version, &local_version) {
        if local_version != remote_version {
            log(&format!(
                "本地数据版本 {local_version} 比远端 {remote_version} 新，保留本地数据"
            ));
        }
        log(&format!("使用本地离线数据（版本 {local_version}）"));
        return Ok(PreparedUpdate {
            remote_version,
            temp_version: info.temp,
            zip: None,
        });
    }
    let data_urls = if info.data_urls.is_empty() {
        fallback_urls.to_vec()
    } else {
        info.data_urls
    };
    log(&format!(
        "开始下载离线数据包（{} 个来源）...",
        data_urls.len()
    ));
    let zip = cache_root.join("an.db.zip");
    for (index, url) in data_urls.iter().enumerate() {
        let position = format!("来源 {}/{}", index + 1, data_urls.len());
        log(&format!("尝试{position} ..."));
        let started = Instant::now();
        match bridge.download(url, &zip).await {
            Ok(receipt) if tokio::fs::try_exists(&zip).await.unwrap_or(false) => {
                let actual = match sha256_file_async(zip.clone()).await {
                    Ok(actual) => actual,
                    Err(error) => {
                        log(&format!(
                            "{position} 校验失败（耗时 {} ms）：{error}",
                            started.elapsed().as_millis()
                        ));
                        let _ = tokio::fs::remove_file(&zip).await;
                        continue;
                    }
                };
                match hash_verdict(expected_sha256, &actual) {
                    Ok(note) => {
                        log(&format!(
                            "{position} 下载完成：HTTP {}，{} 字节，耗时 {} ms，{note}",
                            receipt.status,
                            receipt.bytes,
                            started.elapsed().as_millis()
                        ));
                        return Ok(PreparedUpdate {
                            remote_version,
                            temp_version: info.temp,
                            zip: Some(zip),
                        });
                    }
                    Err(error) => {
                        log(&format!(
                            "{position} 校验失败（耗时 {} ms）：{error}，已丢弃",
                            started.elapsed().as_millis()
                        ));
                        let _ = tokio::fs::remove_file(&zip).await;
                    }
                }
            }
            Ok(receipt) => log(&format!(
                "下载失败（{position}，HTTP {}，没有生成文件，耗时 {} ms）",
                receipt.status,
                started.elapsed().as_millis()
            )),
            Err(error) => log(&format!(
                "下载失败（{position}，耗时 {} ms）：{error}",
                started.elapsed().as_millis()
            )),
        }
    }
    Err("离线数据包下载失败，请检查网络后重试".to_string())
}

async fn read_text_trim_async(path: &Path) -> String {
    tokio::fs::read(path)
        .await
        .map(|bytes| String::from_utf8_lossy(&bytes).trim().to_string())
        .unwrap_or_default()
}

struct UpdatePlan {
    date: Date,
    runtime: PathBuf,
    remote_version: String,
    train_names: Vec<String>,
    station_names: Vec<String>,
    records: Vec<TimetableRecord>,
    cancelled_codes: Vec<String>,
}

enum PlanLoad {
    Ready(UpdatePlan),
    Failed(UpdateOutcome),
}

enum SyncPrepare {
    Ready(PreparedUpdate),
    Failed(UpdateOutcome),
}

/// 先解包到临时目录验包，确认关键文件存在后才覆盖 `runtime`。
fn extract_archive_at(
    cache_root: &Path,
    zip_path: &Path,
    destination: &Path,
) -> Result<(), String> {
    let staging = cache_root.join("_unzip");
    if staging.exists() {
        fs::remove_dir_all(&staging).map_err(|error| format!("清理临时解包目录失败：{error}"))?;
    }
    fs::create_dir_all(&staging).map_err(|error| format!("创建临时解包目录失败：{error}"))?;

    let result = extract_archive_files(zip_path, &staging, destination);
    if result.is_ok() {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

fn install_archive(cache_root: &Path, zip: &Path, log: &LogSink) -> Result<(), String> {
    let runtime = cache_root.join("runtime");
    emit_log(log, "下载完成，正在解包 ...");
    extract_archive_at(cache_root, zip, &runtime)?;
    emit_log(
        log,
        &format!(
            "离线数据已更新（包内版本 {}）",
            read_text_trim(&runtime.join("ver.txt"))
        ),
    );
    Ok(())
}

fn load_update_plan(
    cache_root: &Path,
    service_date: &str,
    prepared: PreparedUpdate,
    log: &LogSink,
) -> Result<PlanLoad, String> {
    let date: Date = service_date
        .parse()
        .map_err(|error| format!("解析服务日失败：{error}"))?;
    fs::create_dir_all(cache_root).map_err(|error| format!("创建缓存目录失败：{error}"))?;
    let runtime = cache_root.join("runtime");
    let remote_version = prepared.remote_version;
    if remote_version.is_empty() {
        return Ok(PlanLoad::Failed(UpdateOutcome::failed(
            service_date,
            UpdateFailure::Network,
            "无法获取远端数据版本号",
        )));
    }
    if let Some(zip) = &prepared.zip {
        install_archive(cache_root, zip, log)?;
    }

    emit_log(log, "正在解析图定列车数据 ...");
    if !runtime.join("t_i").is_file()
        || !runtime.join("s_i").is_file()
        || !runtime.join("t_rule").is_file()
    {
        return Ok(PlanLoad::Failed(UpdateOutcome::failed(
            service_date,
            UpdateFailure::Validation,
            "离线数据文件不完整（缺少 t_i 或 s_i）",
        )));
    }
    let train_index =
        fs::read(runtime.join("t_i")).map_err(|error| format!("读取离线车次索引失败：{error}"))?;
    let station_index =
        fs::read(runtime.join("s_i")).map_err(|error| format!("读取离线站名索引失败：{error}"))?;
    let rule_text = fs::read(runtime.join("t_rule"))
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .map_err(|error| format!("读取离线开行规则失败：{error}"))?;
    let train_names = read_index_file(&train_index);
    let station_names = read_index_file(&station_index);
    let rules = read_rule_file(&rule_text);
    if train_names.is_empty() || station_names.is_empty() {
        return Ok(PlanLoad::Failed(UpdateOutcome::failed(
            service_date,
            UpdateFailure::Validation,
            "离线数据文件不完整（缺少 t_i 或 s_i）",
        )));
    }

    let mut buckets = BTreeMap::new();
    for entry in fs::read_dir(&runtime).map_err(|error| format!("读取离线数据目录失败：{error}"))?
    {
        let entry = entry.map_err(|error| format!("读取离线数据文件失败：{error}"))?;
        let name = entry.file_name();
        let Some(bucket) = crate::bucket_number(&name.to_string_lossy()) else {
            continue;
        };
        let bytes = fs::read(entry.path()).map_err(|error| format!("读取离线分桶失败：{error}"))?;
        buckets.insert(bucket, bytes);
    }

    let mut records = parse_all_buckets(&buckets, date, &train_names, &station_names, &rules);
    emit_log(log, &format!("图定列车匹配到 {} 趟", records.len()));
    if records.is_empty() {
        let message = format!(
            "按 {} 没有匹配到任何车次，未覆盖原有数据。请检查开行日期是否在数据版本 {remote_version} 的有效期内。",
            slash_date(date)
        );
        emit_log(log, &message);
        return Ok(PlanLoad::Failed(UpdateOutcome::failed(
            service_date,
            UpdateFailure::NoService,
            &message,
        )));
    }

    let mut cancelled_codes = Vec::new();
    if let Ok(bytes) = fs::read(runtime.join("sch.dat")) {
        let cancellations = read_cancellations(&bytes);
        if !cancellations.is_empty() {
            cancelled_codes = mark_cancelled(&mut records, date, &cancellations);
            emit_log(
                log,
                &format!(
                    "按路路通停运记录标记 {} 趟为低优先级停运",
                    cancelled_codes.len()
                ),
            );
        }
    }
    Ok(PlanLoad::Ready(UpdatePlan {
        date,
        runtime,
        remote_version,
        train_names,
        station_names,
        records,
        cancelled_codes,
    }))
}

#[allow(clippy::too_many_arguments)]
fn finalize_update_plan(
    plan: UpdatePlan,
    data_dir: &Path,
    now_ms: i64,
    existing_train_count: usize,
    mode: UpdateMode,
    add_stations: bool,
    added_temp: usize,
    staged: &mut StagedSnapshotCommit,
    log: &LogSink,
) -> Result<UpdateOutcome, String> {
    let UpdatePlan {
        date,
        runtime,
        remote_version,
        train_names,
        station_names,
        mut records,
        cancelled_codes,
    } = plan;
    let service_date = staged.service_date().to_string();
    let existing_train_count = if mode == UpdateMode::All {
        count_timetable_file_trains(&read_text_trim(&data_dir.join("列车时刻表.txt")))
    } else {
        existing_train_count
    };
    if existing_train_count > 1000 && records.len() * 3 < existing_train_count {
        let message = format!(
            "按 {} 只匹配到 {} 趟车，而现有数据有 {existing_train_count} 趟，日期可能填错了，已取消写入（原有数据未改动）。",
            slash_date(date),
            records.len()
        );
        emit_log(log, &message);
        return Ok(UpdateOutcome::failed(
            &service_date,
            UpdateFailure::Validation,
            &message,
        ));
    }

    let text = build_timetable_text(date, &remote_version, &mut records);
    let mut new_stations = 0;
    if mode == UpdateMode::All {
        new_stations = write_main_data(
            MainDataUpdate {
                data_dir,
                runtime: &runtime,
                now_ms,
                remote_version: &remote_version,
                train_names: &train_names,
                station_names: &station_names,
                records: &records,
                timetable_text: &text,
                add_stations,
            },
            &mut |line| emit_log(log, line),
        )?;
    }
    let fetched_at = jiff::Timestamp::from_millisecond(now_ms)
        .map_err(|error| format!("时间戳超出可表示范围：{error}"))?
        .to_string();
    staged
        .stage_snapshot(
            &service_date,
            &text,
            SnapshotWriteOptions {
                train_count: Some(records.len()),
                data_version: Some(remote_version.clone()),
                fetched_at: Some(fetched_at),
                source: Some("lulutong".to_string()),
            },
        )
        .map_err(|error| format!("暂存日期快照失败：{error}"))?;

    let priority = service_status_source_priority("lulutong");
    for code in &cancelled_codes {
        let mut record =
            ServiceStatusRecord::new(code, &service_date, RunStatus::Stopped, now_ms, "lulutong");
        record.source_priority = Some(priority);
        if let Err(error) = staged.stage_status(record) {
            emit_log(
                log,
                &format!("写入路路通停运状态失败（不影响快照）：{error}"),
            );
        }
    }
    if !cancelled_codes.is_empty() {
        emit_log(
            log,
            &format!(
                "已写入 {} 条路路通停运状态（低优先级）",
                cancelled_codes.len()
            ),
        );
    }

    let mut outcome = UpdateOutcome::ok(&service_date, records.len(), &remote_version);
    outcome.station_count = station_names.len();
    outcome.new_stations = new_stations;
    outcome.temp_trains = added_temp;
    outcome.service_date = slash_date(date);
    outcome.snapshot_date = iso_date(date);
    outcome.message = if mode == UpdateMode::All {
        "更新完成".to_string()
    } else {
        "日期快照已更新".to_string()
    };
    Ok(outcome)
}

/// 按服务日物化路路通离线包，并把结果暂存到同步事务中。
pub struct LuLuTongMaterializer<B: UpdateBridge = NetworkBridge> {
    cache_root: PathBuf,
    data_dir: PathBuf,
    include_temp: bool,
    now_ms: i64,
    bridge: B,
    prepared: Option<PreparedUpdate>,
    temp_port: Option<Box<dyn TempSupplementPort>>,
    async_temp_port: Option<Box<dyn AsyncTempSupplementPort>>,
    version_url: Option<String>,
    fallback_urls: Vec<String>,
    expected_sha256: Option<String>,
    log: LogSink,
}

impl<B: UpdateBridge> LuLuTongMaterializer<B> {
    pub fn with_bridge(
        cache_root: PathBuf,
        now_ms: i64,
        bridge: B,
        log: Box<dyn FnMut(&str) + Send>,
    ) -> Self {
        Self {
            data_dir: cache_root.clone(),
            cache_root,
            include_temp: false,
            now_ms,
            bridge,
            prepared: None,
            temp_port: None,
            async_temp_port: None,
            version_url: configured_version_url(),
            fallback_urls: configured_data_urls(),
            expected_sha256: None,
            log: Arc::new(Mutex::new(log)),
        }
    }

    /// 显式指定路路通来源，覆盖构造时从环境变量读取的值。
    pub fn with_source(
        mut self,
        version_url: impl Into<String>,
        fallback_urls: Vec<String>,
        sha256: Option<String>,
    ) -> Self {
        self.version_url = Some(version_url.into());
        self.fallback_urls = fallback_urls;
        self.expected_sha256 = sha256;
        self
    }

    /// 使用 async 预取结果，跳过物化器内部的版本检查与下载。
    pub fn with_prepared(mut self, prepared: PreparedUpdate) -> Self {
        self.prepared = Some(prepared);
        self
    }

    /// 在阻塞上下文解压预取包并覆盖 runtime；成功后清空 zip，避免逐日重复解包。
    pub fn install_prepared_archive(&mut self) -> Result<(), String> {
        let Some(prepared) = self.prepared.as_mut() else {
            return Err("解压预取包需要先准备离线数据包".to_string());
        };
        let Some(zip) = prepared.zip.clone() else {
            return Ok(());
        };
        install_archive(&self.cache_root, &zip, &self.log)?;
        prepared.zip = None;
        Ok(())
    }

    /// 启用 12306 临客补录，并指定读取 `设置.ini` 的数据目录。
    pub fn with_temp_port(mut self, data_dir: PathBuf, port: Box<dyn TempSupplementPort>) -> Self {
        self.data_dir = data_dir;
        self.include_temp = true;
        self.temp_port = Some(port);
        self
    }

    /// 启用异步临客补录；网络请求与限速等待都不占用阻塞池。
    pub fn with_async_temp_port(mut self, port: Box<dyn AsyncTempSupplementPort>) -> Self {
        self.include_temp = true;
        self.async_temp_port = Some(port);
        self
    }

    /// 一键更新：重写主数据文件并暂存日期快照。
    pub fn materialize_all(
        &mut self,
        service_date: &str,
        staged: &mut StagedSnapshotCommit,
        existing_train_count: usize,
        add_stations: bool,
    ) -> Result<UpdateOutcome, String> {
        self.update(
            service_date,
            staged,
            existing_train_count,
            UpdateMode::All,
            add_stations,
        )
    }

    fn log(&self, line: &str) {
        emit_log(&self.log, line);
    }

    fn fetch_remote_info(&mut self) -> Option<RemoteInfo> {
        let url = self.version_url.clone()?;
        let text = self.bridge.fetch_text(&url).unwrap_or_default();
        Some(parse_remote_info(&text))
    }

    fn download_first(
        &mut self,
        urls: &[String],
        target: &Path,
        expected_sha256: Option<&str>,
    ) -> bool {
        for (index, url) in urls.iter().enumerate() {
            let position = format!("来源 {}/{}", index + 1, urls.len());
            self.log(&format!("尝试{position} ..."));
            let started = Instant::now();
            match self.bridge.download(url, target) {
                Ok(receipt) if target.is_file() => {
                    let actual = match sha256_file(target) {
                        Ok(actual) => actual,
                        Err(error) => {
                            self.log(&format!(
                                "{position} 校验失败（耗时 {} ms）：{error}",
                                started.elapsed().as_millis()
                            ));
                            let _ = fs::remove_file(target);
                            continue;
                        }
                    };
                    match hash_verdict(expected_sha256, &actual) {
                        Ok(note) => {
                            self.log(&format!(
                                "{position} 下载完成：HTTP {}，{} 字节，耗时 {} ms，{note}",
                                receipt.status,
                                receipt.bytes,
                                started.elapsed().as_millis()
                            ));
                            return true;
                        }
                        Err(error) => {
                            self.log(&format!(
                                "{position} 校验失败（耗时 {} ms）：{error}，已丢弃",
                                started.elapsed().as_millis()
                            ));
                            let _ = fs::remove_file(target);
                        }
                    }
                }
                Ok(receipt) => self.log(&format!(
                    "下载失败（{position}，HTTP {}，没有生成文件，耗时 {} ms）",
                    receipt.status,
                    started.elapsed().as_millis()
                )),
                Err(error) => self.log(&format!(
                    "下载失败（{position}，耗时 {} ms）：{error}",
                    started.elapsed().as_millis()
                )),
            }
        }
        false
    }

    fn update(
        &mut self,
        service_date: &str,
        staged: &mut StagedSnapshotCommit,
        existing_train_count: usize,
        mode: UpdateMode,
        add_stations: bool,
    ) -> Result<UpdateOutcome, String> {
        match self.update_inner(
            service_date,
            staged,
            existing_train_count,
            mode,
            add_stations,
        ) {
            Ok(outcome) => Ok(outcome),
            Err(message) => {
                self.log(&format!("更新失败：{message}"));
                Ok(UpdateOutcome::failed(
                    service_date,
                    UpdateFailure::Unknown,
                    &message,
                ))
            }
        }
    }

    fn update_inner(
        &mut self,
        service_date: &str,
        staged: &mut StagedSnapshotCommit,
        existing_train_count: usize,
        mode: UpdateMode,
        add_stations: bool,
    ) -> Result<UpdateOutcome, String> {
        let prepared = match self.prepare_update_sync(service_date)? {
            SyncPrepare::Ready(prepared) => prepared,
            SyncPrepare::Failed(outcome) => return Ok(outcome),
        };
        let mut plan = match load_update_plan(&self.cache_root, service_date, prepared, &self.log)?
        {
            PlanLoad::Ready(plan) => plan,
            PlanLoad::Failed(outcome) => return Ok(outcome),
        };
        let mut added_temp = 0;
        if self.include_temp {
            added_temp = if let Some(port) = self.temp_port.as_mut() {
                let sink = self.log.clone();
                let mut log = |line: &str| emit_log(&sink, line);
                supplement_temporary_trains(
                    &mut **port,
                    &plan.runtime,
                    &self.data_dir,
                    service_date,
                    &mut plan.records,
                    staged,
                    self.now_ms,
                    &mut log,
                )
            } else {
                self.log("未配置 12306 补录桥，跳过临客补录");
                0
            };
            self.log(&format!(
                "从 12306 补录临客/缺失车次 {added_temp} 趟（停运车在搜索时实时核验）"
            ));
        }

        finalize_update_plan(
            plan,
            &self.data_dir,
            self.now_ms,
            existing_train_count,
            mode,
            add_stations,
            added_temp,
            staged,
            &self.log,
        )
    }

    fn prepare_update_sync(&mut self, service_date: &str) -> Result<SyncPrepare, String> {
        if let Some(prepared) = self.prepared.take() {
            return Ok(SyncPrepare::Ready(prepared));
        }
        self.log("正在检查路路通数据版本 ...");
        let Some(info) = self.fetch_remote_info() else {
            return Ok(SyncPrepare::Failed(UpdateOutcome::failed(
                service_date,
                UpdateFailure::Network,
                SOURCE_HINT,
            )));
        };
        let remote_version = info.data.clone();
        if remote_version.is_empty() {
            return Ok(SyncPrepare::Failed(UpdateOutcome::failed(
                service_date,
                UpdateFailure::Network,
                "无法获取远端数据版本号",
            )));
        }
        self.log(&format!(
            "远端数据版本：{remote_version}{}",
            if info.temp.is_empty() {
                String::new()
            } else {
                format!("，临客版本：{}", info.temp)
            }
        ));
        let runtime = self.cache_root.join("runtime");
        let local_version = read_text_trim(&runtime.join("ver.txt"));
        let runtime_ok = runtime.join("t_i").is_file()
            && runtime.join("s_i").is_file()
            && runtime.join("t_rule").is_file();
        let zip = if !runtime_ok || is_newer_version(&remote_version, &local_version) {
            self.log("开始下载离线数据包 ...");
            let zip = self.cache_root.join("an.db.zip");
            let data_urls = if info.data_urls.is_empty() {
                self.fallback_urls.clone()
            } else {
                info.data_urls.clone()
            };
            let expected_sha256 = self.expected_sha256.clone();
            if !self.download_first(&data_urls, &zip, expected_sha256.as_deref()) {
                return Ok(SyncPrepare::Failed(UpdateOutcome::failed(
                    service_date,
                    UpdateFailure::Network,
                    "离线数据包下载失败，请检查网络后重试",
                )));
            }
            Some(zip)
        } else {
            if local_version != remote_version {
                self.log(&format!(
                    "本地数据版本 {local_version} 比远端 {remote_version} 新，保留本地数据"
                ));
            }
            self.log(&format!("使用本地离线数据（版本 {local_version}）"));
            None
        };
        Ok(SyncPrepare::Ready(PreparedUpdate {
            remote_version,
            temp_version: info.temp,
            zip,
        }))
    }

    /// 异步物化：文件解析与主数据写入走阻塞桥，12306 补录走异步网络。
    pub async fn materialize_all_async(
        &mut self,
        service_date: &str,
        staged: &mut StagedSnapshotCommit,
        existing_train_count: usize,
        add_stations: bool,
        bridge: &dyn BlockingBridge,
    ) -> Result<UpdateOutcome, String> {
        match self
            .materialize_all_async_inner(
                service_date,
                staged,
                existing_train_count,
                add_stations,
                bridge,
            )
            .await
        {
            Ok(outcome) => Ok(outcome),
            Err(message) => {
                self.log(&format!("更新失败：{message}"));
                Ok(UpdateOutcome::failed(
                    service_date,
                    UpdateFailure::Unknown,
                    &message,
                ))
            }
        }
    }

    async fn materialize_all_async_inner(
        &mut self,
        service_date: &str,
        staged: &mut StagedSnapshotCommit,
        existing_train_count: usize,
        add_stations: bool,
        bridge: &dyn BlockingBridge,
    ) -> Result<UpdateOutcome, String> {
        let prepared = self
            .prepared
            .take()
            .ok_or_else(|| "异步物化需要先预取离线数据包".to_string())?;
        let cache_root = self.cache_root.clone();
        let date = service_date.to_string();
        let log = self.log.clone();
        let loaded = blocking_run(bridge, move || {
            load_update_plan(&cache_root, &date, prepared, &log)
        })
        .await??;
        let mut plan = match loaded {
            PlanLoad::Ready(plan) => plan,
            PlanLoad::Failed(outcome) => return Ok(outcome),
        };

        let mut added_temp = 0;
        if self.include_temp {
            if let Some(port) = self.async_temp_port.as_mut() {
                let sink = self.log.clone();
                let log = move |line: &str| emit_log(&sink, line);
                added_temp = supplement_temporary_trains_async(
                    port.as_mut(),
                    &plan.runtime,
                    &self.data_dir,
                    service_date,
                    &mut plan.records,
                    staged,
                    self.now_ms,
                    &log,
                )
                .await;
            } else {
                self.log("未配置 12306 异步补录桥，跳过临客补录");
            }
            self.log(&format!(
                "从 12306 补录临客/缺失车次 {added_temp} 趟（停运车在搜索时实时核验）"
            ));
        }

        let data_dir = self.data_dir.clone();
        let now_ms = self.now_ms;
        let log = self.log.clone();
        let mut finalized = staged.clone();
        let (outcome, finalized) = blocking_run(bridge, move || {
            let outcome = finalize_update_plan(
                plan,
                &data_dir,
                now_ms,
                existing_train_count,
                UpdateMode::All,
                add_stations,
                added_temp,
                &mut finalized,
                &log,
            )?;
            Ok::<_, String>((outcome, finalized))
        })
        .await??;
        *staged = finalized;
        Ok(outcome)
    }
}

impl<B: UpdateBridge> SnapshotMaterializer for LuLuTongMaterializer<B> {
    fn materialize(&mut self, service_date: &str) -> Result<UpdateOutcome, String> {
        Ok(UpdateOutcome::failed(
            service_date,
            UpdateFailure::Validation,
            "路路通更新需要通过暂存事务提交",
        ))
    }

    fn materialize_staged(
        &mut self,
        service_date: &str,
        staged: &mut StagedSnapshotCommit,
        existing_train_count: usize,
    ) -> Option<Result<UpdateOutcome, String>> {
        Some(self.update(
            service_date,
            staged,
            existing_train_count,
            UpdateMode::Snapshot,
            false,
        ))
    }
}

impl LuLuTongMaterializer<NetworkBridge> {
    pub fn new<L>(
        cache_root: PathBuf,
        data_dir: PathBuf,
        now_ms: i64,
        include_temp: bool,
        log: L,
    ) -> Self
    where
        L: FnMut(&str) + Send + 'static,
    {
        let mut materializer = Self::with_bridge(cache_root, now_ms, NetworkBridge, Box::new(log));
        materializer.data_dir = data_dir.clone();
        if include_temp {
            let origins =
                crate::data_source::load_cached_origins(&data_dir).unwrap_or_else(|error| {
                    eprintln!("读取在线入口失败，临客补录将不访问 12306：{error}");
                    Default::default()
                });
            materializer = materializer
                .with_temp_port(
                    data_dir,
                    Box::new(NetworkTempSupplementPort::new(origins.clone())),
                )
                .with_async_temp_port(Box::new(AsyncNetworkTempSupplementPort::new(origins)));
        }
        materializer
    }
}

/// 解析远端 `android.ver`：优先 `version` 对象，缺失时回退整段文本。
pub fn parse_remote_info(text: &str) -> RemoteInfo {
    let text = text.trim_start_matches('\u{feff}');
    let scope = version_object_scope(text).unwrap_or(text);
    let mut info = RemoteInfo {
        data: extract_date_field(scope, "data").unwrap_or_default(),
        temp: extract_date_field(scope, "temp").unwrap_or_default(),
        data_urls: extract_urls(text, "dataUrl"),
        temp_urls: extract_urls(text, "tempUrl"),
    };
    if info.data.is_empty() {
        info.data = extract_date_field(text, "data").unwrap_or_default();
    }
    info
}

fn version_object_scope(text: &str) -> Option<&str> {
    let start = text.find("\"version\"")? + "\"version\"".len();
    let rest = &text[start..];
    let colon = rest.find(':')?;
    let after = rest[colon + 1..].trim_start();
    let inner = after.strip_prefix('{')?;
    let end = inner.find('}')?;
    Some(&inner[..end])
}

fn extract_date_field(text: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let bytes = text.as_bytes();
    let mut search = 0;
    while let Some(relative) = text[search..].find(&needle) {
        let start = search + relative;
        let mut index = start + needle.len();
        index = skip_whitespace(bytes, index);
        if bytes.get(index) != Some(&b':') {
            search = start + 1;
            continue;
        }
        index = skip_whitespace(bytes, index + 1);
        if bytes.get(index) != Some(&b'"') {
            search = start + 1;
            continue;
        }
        index += 1;
        let end = index + 8;
        if end >= bytes.len()
            || !bytes[index..end].iter().all(u8::is_ascii_digit)
            || bytes[end] != b'"'
        {
            search = start + 1;
            continue;
        }
        return Some(text[index..end].to_string());
    }
    None
}

fn skip_whitespace(bytes: &[u8], mut index: usize) -> usize {
    while bytes.get(index).is_some_and(u8::is_ascii_whitespace) {
        index += 1;
    }
    index
}

fn extract_urls(text: &str, key: &str) -> Vec<String> {
    let needle = format!("\"{key}\"");
    let Some(start) = text.find(&needle) else {
        return Vec::new();
    };
    let bytes = text.as_bytes();
    let mut index = skip_whitespace(bytes, start + needle.len());
    if bytes.get(index) != Some(&b':') {
        return Vec::new();
    }
    index = skip_whitespace(bytes, index + 1);
    if bytes.get(index) != Some(&b'[') {
        return Vec::new();
    }
    let inner_start = index + 1;
    let Some(inner_end) = text[inner_start..].find(']').map(|end| inner_start + end) else {
        return Vec::new();
    };
    let inner = &text[inner_start..inner_end];
    let mut urls = Vec::new();
    let mut cursor = 0;
    while let Some(relative) = inner[cursor..].find('"') {
        let quote = cursor + relative;
        let value_start = quote + 1;
        let Some(value_end) = inner[value_start..].find('"').map(|end| value_start + end) else {
            break;
        };
        let value = &inner[value_start..value_end];
        if crate::data_source::validate_url(value).is_ok() {
            urls.push(value.to_string());
        }
        cursor = value_end + 1;
    }
    urls
}

fn read_text_trim(path: &Path) -> String {
    fs::read(path)
        .map(|bytes| String::from_utf8_lossy(&bytes).trim().to_string())
        .unwrap_or_default()
}

fn slash_date(date: Date) -> String {
    format!("{:04}/{:02}/{:02}", date.year(), date.month(), date.day())
}

fn iso_date(date: Date) -> String {
    date.to_string()
}

fn extract_archive_files(
    zip_path: &Path,
    staging: &Path,
    destination: &Path,
) -> Result<(), String> {
    let file = File::open(zip_path)
        .map_err(|error| format!("打开离线数据包失败：{}：{error}", zip_path.display()))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|error| format!("读取离线数据包失败：{error}"))?;
    let mut names = Vec::new();
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| format!("读取离线数据包条目失败：{error}"))?;
        if entry.is_dir() {
            continue;
        }
        let name = entry
            .name()
            .map_err(|error| format!("读取离线数据包条目名失败：{error}"))?
            .to_string();
        validate_top_level_name(&name)?;
        let mut bytes = Vec::new();
        entry
            .read_to_end(&mut bytes)
            .map_err(|error| format!("读取离线数据包条目失败：{name}：{error}"))?;
        fs::write(staging.join(&name), bytes)
            .map_err(|error| format!("写入临时解包文件失败：{name}：{error}"))?;
        names.push(name);
    }

    let upper: Vec<String> = names.iter().map(|name| name.to_ascii_uppercase()).collect();
    let has_train_index = upper.iter().any(|name| name == "T.I" || name == "T_I");
    let has_station_index = upper.iter().any(|name| name == "S.I" || name == "S_I");
    let has_rule = upper
        .iter()
        .any(|name| name == "T.RULE" || name == "T_RULE");
    if !has_train_index || !has_station_index || !has_rule {
        return Err(format!(
            "离线数据包缺少 t_i / s_i / t_rule（或 t.i / s.i / t.rule），已放弃写入；实际文件：{}",
            names.join(", ")
        ));
    }

    fs::create_dir_all(destination).map_err(|error| format!("创建离线数据目录失败：{error}"))?;
    let mut dat_count = 0;
    for name in &names {
        let (target, is_train_bucket) = normalize_archive_name(name);
        if is_train_bucket {
            dat_count += 1;
        }
        let bytes = fs::read(staging.join(name))
            .map_err(|error| format!("读取临时解包文件失败：{name}：{error}"))?;
        fs::write(destination.join(target), bytes)
            .map_err(|error| format!("写入离线数据文件失败：{name}：{error}"))?;
    }
    if dat_count == 0 {
        return Err("离线数据包中没有 t*.dat，已放弃写入".to_string());
    }
    Ok(())
}

fn validate_top_level_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.starts_with('/')
        || name.contains('/')
        || name.contains('\\')
        || name.contains(':')
    {
        return Err(format!("离线数据包包含非法路径：{name}"));
    }
    Ok(())
}

/// 把包内文件名规范成运行时文件名；返回 `(目标名, 是否 t*.dat)`。
fn normalize_archive_name(name: &str) -> (String, bool) {
    let upper = name.to_ascii_uppercase();
    if let Some(digits) = upper
        .strip_prefix('S')
        .and_then(|rest| rest.strip_suffix(".DAT"))
        .filter(|digits| !digits.is_empty() && digits.chars().all(|ch| ch.is_ascii_digit()))
    {
        return (format!("s{digits}.dat"), false);
    }
    if let Some(digits) = upper
        .strip_prefix('T')
        .and_then(|rest| rest.strip_suffix(".DAT"))
        .filter(|digits| !digits.is_empty() && digits.chars().all(|ch| ch.is_ascii_digit()))
    {
        return (format!("t{digits}.dat"), true);
    }
    match upper.as_str() {
        "S.I" | "S_I" => ("s_i".to_string(), false),
        "T.I" | "T_I" => ("t_i".to_string(), false),
        "T.RULE" | "T_RULE" => ("t_rule".to_string(), false),
        _ => (name.to_string(), false),
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use train_core::DiscoveredTrain;
    use train_core::StationBoardResult;

    use super::*;

    const NOW: i64 = 1_798_761_600_000; // 2026-12-01T00:00:00Z

    struct ScriptedBridge {
        version: String,
        downloads: BTreeMap<String, Vec<u8>>,
    }

    impl UpdateBridge for ScriptedBridge {
        fn fetch_text(&mut self, _url: &str) -> Result<String, String> {
            Ok(self.version.clone())
        }

        fn download(&mut self, url: &str, target: &Path) -> Result<DownloadReceipt, String> {
            let bytes = self
                .downloads
                .get(url)
                .ok_or_else(|| "没有配置下载内容".to_string())?;
            fs::write(target, bytes).map_err(|error| error.to_string())?;
            Ok(DownloadReceipt {
                status: 200,
                bytes: bytes.len() as u64,
            })
        }
    }

    struct AsyncScriptedBridge {
        version: String,
        downloads: BTreeMap<String, Result<Vec<u8>, String>>,
    }

    #[async_trait]
    impl AsyncUpdateBridge for AsyncScriptedBridge {
        async fn fetch_text(&self, _url: &str) -> Result<String, String> {
            Ok(self.version.clone())
        }

        async fn download(&self, url: &str, target: &Path) -> Result<DownloadReceipt, String> {
            let bytes = self
                .downloads
                .get(url)
                .ok_or_else(|| "没有配置下载内容".to_string())?
                .clone()?;
            let len = bytes.len() as u64;
            tokio::fs::write(target, bytes)
                .await
                .map_err(|error| error.to_string())?;
            Ok(DownloadReceipt {
                status: 200,
                bytes: len,
            })
        }
    }

    fn temp_root(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "yizhuan-{label}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&root);
        root
    }

    fn index_bytes(items: &[&str]) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&(items.len() as u16).to_be_bytes());
        for item in items {
            bytes.extend_from_slice(&(item.len() as u16).to_be_bytes());
            bytes.extend_from_slice(item.as_bytes());
        }
        bytes
    }

    fn encode_u16_255(value: u16) -> [u8; 2] {
        [(value / 255) as u8, (value % 255) as u8]
    }

    fn encode_u32_base128(mut value: u32) -> [u8; 4] {
        let mut bytes = [0u8; 4];
        for byte in &mut bytes {
            *byte = (value % 128) as u8;
            value /= 128;
        }
        bytes
    }

    fn bucket_bytes(train_index: u16, station_indexes: [u16; 2]) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&encode_u16_255(train_index));
        let mut payload = vec![0u8; 15];
        payload[13..15].copy_from_slice(&encode_u16_255(2));
        payload[3..7].copy_from_slice(&encode_u32_base128(20261201));
        payload[7..11].copy_from_slice(&encode_u32_base128(20261231));
        payload[11..13].copy_from_slice(&encode_u16_255(9));
        bytes.extend_from_slice(&payload);
        for station_index in station_indexes {
            bytes.extend_from_slice(&encode_u16_255(station_index));
            bytes.extend_from_slice(&[8, 0, 5, 0, 0]);
        }
        bytes
    }

    fn cancellation_bytes(train_index: u16) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&encode_u16_255(train_index));
        bytes.extend_from_slice(&encode_u16_255(16384));
        bytes.push(1);
        bytes.push(1);
        bytes.extend_from_slice(&encode_u32_base128(20261201));
        bytes.extend_from_slice(&encode_u32_base128(20261231));
        bytes
    }

    fn write_runtime(root: &Path, version: &str) {
        let runtime = root.join("runtime");
        fs::create_dir_all(&runtime).unwrap();
        fs::write(runtime.join("ver.txt"), version).unwrap();
        fs::write(runtime.join("t_i"), index_bytes(&["G1"])).unwrap();
        fs::write(runtime.join("s_i"), index_bytes(&["甲站", "乙站"])).unwrap();
        fs::write(runtime.join("t_rule"), "").unwrap();
        fs::write(runtime.join("t0.dat"), bucket_bytes(0, [0, 1])).unwrap();
        fs::write(runtime.join("sch.dat"), cancellation_bytes(0)).unwrap();
    }

    fn materializer(root: &Path, version: &str) -> LuLuTongMaterializer<ScriptedBridge> {
        LuLuTongMaterializer::with_bridge(
            root.to_path_buf(),
            NOW,
            ScriptedBridge {
                version: version.to_string(),
                downloads: BTreeMap::new(),
            },
            Box::new(|_line| {}),
        )
        .with_source("http://example.test/android.ver", vec![], None)
    }

    #[test]
    fn parses_version_object_and_legacy_fallbacks() {
        let text = "\u{feff}{\"version\":{\"data\":\"20261205\",\"temp\":\"20261201\"},\
                    \"data\":\"19990101\",\
                    \"dataUrl\":[\"https://example.test/a.db\",\"http://example.test/b.db\"],\
                    \"tempUrl\":[\"http://example.test/temp.db\"]}";
        let info = parse_remote_info(text);
        assert_eq!(info.data, "20261205");
        assert_eq!(info.temp, "20261201");
        assert_eq!(
            info.data_urls,
            vec![
                "https://example.test/a.db".to_string(),
                "http://example.test/b.db".to_string()
            ]
        );
        assert_eq!(info.temp_urls, vec!["http://example.test/temp.db"]);

        let legacy = parse_remote_info("{\"temp\":\"20261202\"}");
        assert_eq!(legacy.data, "");
        assert_eq!(legacy.temp, "20261202");
        let without_object = parse_remote_info("\"data\":\"20261206\"");
        assert_eq!(without_object.data, "20261206");
    }

    #[test]
    fn filters_unsupported_version_urls() {
        let info = parse_remote_info(
            r#"{"data":"20261205",
                "dataUrl":["javascript:alert(1)","https://example.test/a.db","file:///etc/passwd","not-a-url"],
                "tempUrl":["ftp://example.test/t.db","http://example.test/temp.db"]}"#,
        );
        assert_eq!(
            info.data_urls,
            vec!["https://example.test/a.db".to_string()]
        );
        assert_eq!(
            info.temp_urls,
            vec!["http://example.test/temp.db".to_string()]
        );
    }

    #[tokio::test]
    async fn prepares_download_with_mirror_fallback() {
        let root = temp_root("prepare-download");
        let bridge = AsyncScriptedBridge {
            version: "\"version\":{\"data\":\"20261205\"},\
                      \"dataUrl\":[\"http://first.test/an.db\",\"http://second.test/an.db\"]"
                .to_string(),
            downloads: BTreeMap::from([
                (
                    "http://first.test/an.db".to_string(),
                    Err("连接超时".to_string()),
                ),
                (
                    "http://second.test/an.db".to_string(),
                    Ok(b"zip-bytes".to_vec()),
                ),
            ]),
        };
        let logs = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = logs.clone();
        let log = move |line: &str| sink.lock().unwrap().push(line.to_string());
        let prepared = prepare_update_with_source_async(
            &bridge,
            &root,
            "http://example.test/android.ver",
            &[],
            None,
            &log,
        )
        .await
        .unwrap();
        assert_eq!(prepared.remote_version, "20261205");
        let zip = prepared.zip.expect("需要下载数据包");
        assert_eq!(tokio::fs::read(&zip).await.unwrap(), b"zip-bytes");
        let logs = logs.lock().unwrap().clone();
        assert!(logs.iter().any(|line| line.contains("下载失败（来源 1/2")));
        assert!(
            logs.iter()
                .any(|line| line.contains("来源 2/2 下载完成：HTTP 200，9 字节"))
        );
        assert!(logs.iter().any(|line| line
            .contains("SHA-256 4b9a4ac59f3c3aa32273260df6cf4bf358d1c46f8415126aa35b6380d0abb8f7（未配置校验值）")));
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn rejects_sha256_mismatch_and_uses_next_mirror() {
        let root = temp_root("prepare-sha-fallback");
        let bridge = AsyncScriptedBridge {
            version: "\"version\":{\"data\":\"20261205\"}".to_string(),
            downloads: BTreeMap::from([
                (
                    "http://first.test/an.db".to_string(),
                    Ok(b"tampered".to_vec()),
                ),
                (
                    "http://second.test/an.db".to_string(),
                    Ok(b"zip-bytes".to_vec()),
                ),
            ]),
        };
        let logs = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = logs.clone();
        let log = move |line: &str| sink.lock().unwrap().push(line.to_string());
        let urls = vec![
            "http://first.test/an.db".to_string(),
            "http://second.test/an.db".to_string(),
        ];
        let prepared = prepare_update_with_source_async(
            &bridge,
            &root,
            "http://example.test/android.ver",
            &urls,
            Some("4b9a4ac59f3c3aa32273260df6cf4bf358d1c46f8415126aa35b6380d0abb8f7"),
            &log,
        )
        .await
        .unwrap();
        let zip = prepared.zip.expect("第二个镜像应下载成功");
        assert_eq!(tokio::fs::read(&zip).await.unwrap(), b"zip-bytes");
        let logs = logs.lock().unwrap().clone();
        assert!(
            logs.iter()
                .any(|line| line.contains("来源 1/2 校验失败") && line.contains("已丢弃"))
        );
        assert!(
            logs.iter()
                .any(|line| line.contains("来源 2/2 下载完成") && line.contains("SHA-256 匹配"))
        );
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn rejects_all_sha256_mismatches_without_committing() {
        let root = temp_root("prepare-sha-mismatch");
        let bridge = AsyncScriptedBridge {
            version: "\"version\":{\"data\":\"20261205\"}".to_string(),
            downloads: BTreeMap::from([(
                "http://first.test/an.db".to_string(),
                Ok(b"tampered".to_vec()),
            )]),
        };
        let urls = vec!["http://first.test/an.db".to_string()];
        let error = prepare_update_with_source_async(
            &bridge,
            &root,
            "http://example.test/android.ver",
            &urls,
            Some("4b9a4ac59f3c3aa32273260df6cf4bf358d1c46f8415126aa35b6380d0abb8f7"),
            &|_| {},
        )
        .await
        .unwrap_err();
        assert!(error.contains("下载失败"), "{error}");
        assert!(!root.join("an.db.zip").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn prepare_reuses_newer_local_runtime() {
        let root = temp_root("prepare-local");
        write_runtime(&root, "20261206");
        let bridge = AsyncScriptedBridge {
            version: "\"version\":{\"data\":\"20261205\"}".to_string(),
            downloads: BTreeMap::new(),
        };
        let prepared = prepare_update_with_source_async(
            &bridge,
            &root,
            "http://example.test/android.ver",
            &[],
            None,
            &|_| {},
        )
        .await
        .unwrap();
        assert_eq!(prepared.remote_version, "20261205");
        assert!(prepared.zip.is_none());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn normalizes_archive_names_and_rejects_unsafe_paths() {
        assert_eq!(
            normalize_archive_name("T12.DAT"),
            ("t12.dat".to_string(), true)
        );
        assert_eq!(
            normalize_archive_name("s7.dat"),
            ("s7.dat".to_string(), false)
        );
        assert_eq!(normalize_archive_name("T.I"), ("t_i".to_string(), false));
        assert_eq!(normalize_archive_name("S_I"), ("s_i".to_string(), false));
        assert_eq!(
            normalize_archive_name("t.rule"),
            ("t_rule".to_string(), false)
        );
        assert_eq!(
            normalize_archive_name("ver.txt"),
            ("ver.txt".to_string(), false)
        );
        assert!(validate_top_level_name("../evil").is_err());
        assert!(validate_top_level_name("nested/file").is_err());
        assert!(validate_top_level_name("C:evil").is_err());
    }

    #[test]
    fn extracts_zip_with_old_and_new_names() {
        let root = temp_root("unzip");
        fs::create_dir_all(&root).unwrap();
        let zip_path = root.join("an.db.zip");
        let file = File::create(&zip_path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, bytes) in [
            ("T.I", index_bytes(&["G1"])),
            ("S_I", index_bytes(&["甲站"])),
            ("T.RULE", b"1 1".to_vec()),
            ("T3.DAT", vec![1, 2, 3]),
            ("S4.DAT", vec![4, 5]),
            ("ver.txt", b"20261205".to_vec()),
        ] {
            writer.start_file(name, options).unwrap();
            writer.write_all(&bytes).unwrap();
        }
        writer.finish().unwrap();

        let staging = root.join("_unzip");
        fs::create_dir_all(&staging).unwrap();
        let runtime = root.join("runtime");
        extract_archive_files(&zip_path, &staging, &runtime).unwrap();
        assert!(runtime.join("t_i").is_file());
        assert!(runtime.join("s_i").is_file());
        assert!(runtime.join("t_rule").is_file());
        assert!(runtime.join("t3.dat").is_file());
        assert!(runtime.join("s4.dat").is_file());
        assert!(runtime.join("ver.txt").is_file());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn materialize_all_rewrites_main_data_and_stages_snapshot() {
        let root = temp_root("materialize-all");
        write_runtime(&root, "20261205");
        fs::write(root.join("列车时刻表.txt"), "OLD\r\n").unwrap();
        fs::write(root.join("车次双编号.txt"), "OLD\r\n").unwrap();
        fs::write(root.join("站台信息.txt"), "OLD\r\n").unwrap();
        fs::write(root.join("全国火车站列表.txt"), "甲站\r\n").unwrap();
        fs::write(
            root.join("火车站经纬度.txt"),
            "火车站名\t经纬度\r\n甲站\t1.000000000000,2.000000000000\r\n",
        )
        .unwrap();
        let mut materializer = materializer(&root, "\"version\":{\"data\":\"20261205\"}");
        let mut staged = StagedSnapshotCommit::new("2026-12-02").unwrap();
        let outcome = materializer
            .materialize_all("2026-12-02", &mut staged, 0, false)
            .unwrap();

        assert!(outcome.success, "{}", outcome.message);
        assert_eq!(outcome.message, "更新完成");
        assert_eq!(outcome.new_stations, 1);
        assert!(staged.has_snapshot());
        let timetable = fs::read(root.join("列车时刻表.txt")).unwrap();
        assert!(timetable.starts_with(&[0xef, 0xbb, 0xbf]));
        let dual = fs::read(root.join("车次双编号.txt")).unwrap();
        assert!(dual.starts_with(&[0xef, 0xbb, 0xbf]));
        assert_eq!(
            fs::read_to_string(root.join("站台信息.txt")).unwrap(),
            "OLD\r\n"
        );
        let stations = fs::read_to_string(root.join("全国火车站列表.txt")).unwrap();
        assert!(stations.contains("甲站"));
        assert!(stations.contains("乙站"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn materializes_offline_runtime_and_stages_cancellations() {
        let root = temp_root("materialize");
        write_runtime(&root, "20261205");
        let mut materializer = materializer(&root, "\"version\":{\"data\":\"20261205\"}");
        let mut staged = StagedSnapshotCommit::new("2026-12-02").unwrap();
        let outcome = materializer
            .materialize_staged("2026-12-02", &mut staged, 0)
            .unwrap()
            .unwrap();
        assert!(outcome.success, "{}", outcome.message);
        assert_eq!(outcome.train_count, 1);
        assert_eq!(outcome.station_count, 2);
        assert_eq!(outcome.version, "20261205");
        assert_eq!(outcome.service_date, "2026/12/02");
        assert_eq!(outcome.snapshot_date, "2026-12-02");
        assert_eq!(outcome.message, "日期快照已更新");
        assert!(staged.has_snapshot());
        let statuses = staged.take_statuses();
        assert_eq!(statuses.len(), 1);
        assert_eq!(statuses[0].train_code, "G1");
        assert_eq!(statuses[0].status, RunStatus::Stopped);
        assert_eq!(statuses[0].source, "lulutong");
        assert_eq!(statuses[0].source_priority, Some(20));

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn materialize_reports_no_service_and_sanity_guard() {
        let root = temp_root("guards");
        write_runtime(&root, "20261205");
        let mut materializer = materializer(&root, "\"version\":{\"data\":\"20261205\"}");

        let mut staged = StagedSnapshotCommit::new("2027-01-01").unwrap();
        let outcome = materializer
            .materialize_staged("2027-01-01", &mut staged, 0)
            .unwrap()
            .unwrap();
        assert!(!outcome.success);
        assert_eq!(outcome.failure, Some(UpdateFailure::NoService));
        assert_eq!(
            outcome.message,
            "按 2027/01/01 没有匹配到任何车次，未覆盖原有数据。请检查开行日期是否在数据版本 20261205 的有效期内。"
        );
        assert!(!staged.has_snapshot());

        let mut staged = StagedSnapshotCommit::new("2026-12-02").unwrap();
        let outcome = materializer
            .materialize_staged("2026-12-02", &mut staged, 1001)
            .unwrap()
            .unwrap();
        assert!(!outcome.success);
        assert_eq!(outcome.failure, Some(UpdateFailure::Validation));
        assert!(outcome.message.contains("日期可能填错了"));
        assert!(!staged.has_snapshot());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn materialize_requires_remote_version_even_with_local_data() {
        let root = temp_root("network");
        write_runtime(&root, "20261205");
        let mut materializer = materializer(&root, "");
        let mut staged = StagedSnapshotCommit::new("2026-12-02").unwrap();
        let outcome = materializer
            .materialize_staged("2026-12-02", &mut staged, 0)
            .unwrap()
            .unwrap();
        assert!(!outcome.success);
        assert_eq!(outcome.failure, Some(UpdateFailure::Network));
        assert_eq!(outcome.message, "无法获取远端数据版本号");
        assert!(!staged.has_snapshot());
        let _ = fs::remove_dir_all(root);
    }

    struct ScriptedTempPort {
        trains: Vec<DiscoveredTrain>,
    }

    impl TempSupplementPort for ScriptedTempPort {
        fn discover(
            &mut self,
            _runtime_dir: &Path,
            _service_date: &str,
            stations: &[String],
            _log: &mut dyn FnMut(&str),
        ) -> Result<StationBoardResult, String> {
            assert!(stations.contains(&"甲站".to_string()));
            assert!(stations.contains(&"乙站".to_string()));
            Ok(StationBoardResult {
                trains: self.trains.clone(),
                queried: 0,
                by_station_name: Default::default(),
            })
        }

        fn check_running(&mut self, code: &str, _service_date: &str) -> RunStatus {
            if code == "G9" {
                RunStatus::Running
            } else {
                RunStatus::Stopped
            }
        }

        fn fetch_stops(
            &mut self,
            _train_no: &str,
            _service_date: &str,
        ) -> Result<Vec<String>, String> {
            Ok(vec![
                "甲站\t08:00\t08:00".to_string(),
                "丙站\t09:00\t09:05".to_string(),
                "乙站\t10:00\t10:00".to_string(),
            ])
        }

        fn sleep_ms(&mut self, millis: u64) {
            assert_eq!(millis, 60);
        }
    }

    #[test]
    fn materialize_with_temp_supplement_adds_missing_trains() {
        let root = temp_root("with-temp");
        write_runtime(&root, "20261205");
        fs::write(root.join("设置.ini"), "FromStation=甲站\nToStation=乙站\n").unwrap();
        let port = ScriptedTempPort {
            trains: vec![DiscoveredTrain {
                code: "G9".to_string(),
                train_no: "24000G9".to_string(),
                from: "甲站".to_string(),
                to: "乙站".to_string(),
            }],
        };
        let mut materializer = materializer(&root, "\"version\":{\"data\":\"20261205\"}")
            .with_temp_port(root.clone(), Box::new(port));
        let mut staged = StagedSnapshotCommit::new("2026-12-02").unwrap();
        let outcome = materializer
            .materialize_staged("2026-12-02", &mut staged, 0)
            .unwrap()
            .unwrap();

        assert!(outcome.success, "{}", outcome.message);
        assert_eq!(outcome.train_count, 2);
        let identities = staged.take_identities();
        assert_eq!(identities.len(), 1);
        assert_eq!(identities[0].train_code, "G9");
        assert_eq!(identities[0].source, "12306-station-board");
        let statuses = staged.take_statuses();
        assert_eq!(statuses.len(), 1);
        assert_eq!(statuses[0].train_code, "G1");
        let draft = staged.take_snapshot().unwrap();
        assert!(draft.text.contains("G9"));
        assert!(draft.text.contains("丙站"));
        assert_eq!(draft.train_count, 2);
        let _ = fs::remove_dir_all(root);
    }

    struct AsyncScriptedTempPort {
        trains: Vec<DiscoveredTrain>,
    }

    #[async_trait::async_trait]
    impl AsyncTempSupplementPort for AsyncScriptedTempPort {
        async fn discover(
            &mut self,
            _runtime_dir: &Path,
            _service_date: &str,
            stations: &[String],
            _log: &(dyn for<'a> Fn(&'a str) + Send + Sync),
        ) -> Result<StationBoardResult, String> {
            assert!(stations.contains(&"甲站".to_string()));
            assert!(stations.contains(&"乙站".to_string()));
            Ok(StationBoardResult {
                trains: self.trains.clone(),
                queried: 0,
                by_station_name: Default::default(),
            })
        }

        async fn check_running(&mut self, code: &str, _service_date: &str) -> RunStatus {
            if code == "G9" {
                RunStatus::Running
            } else {
                RunStatus::Stopped
            }
        }

        async fn fetch_stops(
            &mut self,
            _train_no: &str,
            _service_date: &str,
        ) -> Result<Vec<String>, String> {
            Ok(vec![
                "甲站\t08:00\t08:00".to_string(),
                "丙站\t09:00\t09:05".to_string(),
                "乙站\t10:00\t10:00".to_string(),
            ])
        }

        async fn sleep_ms(&mut self, millis: u64) {
            assert_eq!(millis, 60);
        }
    }

    #[tokio::test]
    async fn async_materialize_supplements_temp_trains() {
        let root = temp_root("async-with-temp");
        write_runtime(&root, "20261205");
        fs::write(root.join("列车时刻表.txt"), "OLD\r\n").unwrap();
        fs::write(root.join("车次双编号.txt"), "OLD\r\n").unwrap();
        fs::write(root.join("站台信息.txt"), "OLD\r\n").unwrap();
        fs::write(root.join("全国火车站列表.txt"), "甲站\r\n").unwrap();
        fs::write(
            root.join("火车站经纬度.txt"),
            "火车站名\t经纬度\r\n甲站\t1.000000000000,2.000000000000\r\n",
        )
        .unwrap();
        fs::write(root.join("设置.ini"), "FromStation=甲站\nToStation=乙站\n").unwrap();
        let port = AsyncScriptedTempPort {
            trains: vec![DiscoveredTrain {
                code: "G9".to_string(),
                train_no: "24000G9".to_string(),
                from: "甲站".to_string(),
                to: "乙站".to_string(),
            }],
        };
        let mut materializer = materializer(&root, "\"version\":{\"data\":\"20261205\"}")
            .with_prepared(PreparedUpdate {
                remote_version: "20261205".to_string(),
                temp_version: String::new(),
                zip: None,
            })
            .with_async_temp_port(Box::new(port));
        let mut staged = StagedSnapshotCommit::new("2026-12-02").unwrap();
        let outcome = materializer
            .materialize_all_async(
                "2026-12-02",
                &mut staged,
                0,
                false,
                &crate::blocking::TokioBlockingBridge,
            )
            .await
            .unwrap();

        assert!(outcome.success, "{}", outcome.message);
        assert_eq!(outcome.train_count, 2);
        assert_eq!(outcome.temp_trains, 1);
        let identities = staged.take_identities();
        assert_eq!(identities.len(), 1);
        assert_eq!(identities[0].train_code, "G9");
        let draft = staged.take_snapshot().unwrap();
        assert!(draft.text.contains("G9"));
        assert!(draft.text.contains("丙站"));
        assert_eq!(draft.train_count, 2);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn materialize_without_bridge_returns_validation_failure() {
        let root = temp_root("plain");
        let mut materializer = materializer(&root, "\"data\":\"20261205\"");
        let outcome = materializer.materialize("2026-12-02").unwrap();
        assert!(!outcome.success);
        assert_eq!(outcome.failure, Some(UpdateFailure::Validation));
        assert_eq!(outcome.message, "路路通更新需要通过暂存事务提交");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn download_limit_aborts_and_removes_partial_file() {
        let root = temp_root("download-limit");
        fs::create_dir_all(&root).unwrap();
        let target = root.join("an.db.zip");
        let mut reader = Cursor::new(vec![7u8; 32]);
        let error = write_download_limited(&mut reader, &target, 16).unwrap_err();
        assert!(error.contains("超过上限"), "{error}");
        assert!(!target.exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn download_limit_accepts_exact_limit() {
        let root = temp_root("download-exact");
        fs::create_dir_all(&root).unwrap();
        let target = root.join("an.db.zip");
        let mut reader = Cursor::new(vec![7u8; 16]);
        let bytes = write_download_limited(&mut reader, &target, 16).unwrap();
        assert_eq!(bytes, 16);
        assert_eq!(fs::metadata(&target).unwrap().len(), 16);
        let _ = fs::remove_dir_all(root);
    }
}
