//! 一键更新执行器：路由与平台外壳只做参数编排，联网、物化与快照提交在这里完成。

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use crate::blocking::{BlockingBridge, TokioBlockingBridge, run as blocking_run};
use crate::data::TIMETABLE_FILE;
use crate::data_source::{self, PreferredUpdate};
use crate::lulutong_update::{
    AsyncNetworkBridge, AsyncUpdateBridge, LuLuTongMaterializer, prepare_update_with_source_async,
};
use crate::package_update::install_package_source_async;
use crate::snapshots::{
    SqliteIdentityStore, SqliteSnapshotLedger, import_station_codes_from_runtime,
    open_snapshots_db, resolve_snapshot_db,
};
use async_trait::async_trait;
use train_core::lulutong::count_timetable_file_trains;
use train_core::{StagedSnapshotCommit, UpdateFailure, UpdateOutcome};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateRequest {
    pub service_date: String,
    pub include_temp: bool,
    pub add_stations: bool,
    pub now_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateReport {
    pub outcome: UpdateOutcome,
    pub logs: Vec<String>,
}

type ProgressSink = Arc<dyn Fn(&str) + Send + Sync>;

/// 可注入的一键更新入口；测试用它替换真实网络与文件写入。
#[async_trait]
pub trait UpdateRunner: Send + Sync {
    async fn update(&self, request: &UpdateRequest) -> Result<UpdateReport, String>;
}

pub struct LocalUpdateRunner {
    data_dir: PathBuf,
    cache_dir: PathBuf,
    bridge: Arc<dyn BlockingBridge>,
    network: Arc<dyn AsyncUpdateBridge>,
    progress: Option<ProgressSink>,
}

impl LocalUpdateRunner {
    pub fn new(data_dir: PathBuf, cache_dir: PathBuf, bridge: Arc<dyn BlockingBridge>) -> Self {
        Self {
            data_dir,
            cache_dir,
            bridge,
            network: Arc::new(AsyncNetworkBridge),
            progress: None,
        }
    }

    /// 使用 tokio 默认阻塞池的本地更新器；供 CLI 与移动端外壳复用。
    pub fn with_tokio_pool(data_dir: PathBuf, cache_dir: PathBuf) -> Self {
        Self::new(data_dir, cache_dir, Arc::new(TokioBlockingBridge))
    }

    /// 替换网络实现；测试用它回放固定响应，生产路径仍用真实网络桥。
    pub fn with_network(mut self, network: Arc<dyn AsyncUpdateBridge>) -> Self {
        self.network = network;
        self
    }

    /// 把真实更新日志同步给外壳，用于阶段提示。
    pub fn with_progress(mut self, progress: ProgressSink) -> Self {
        self.progress = Some(progress);
        self
    }
}

#[async_trait]
impl UpdateRunner for LocalUpdateRunner {
    async fn update(&self, request: &UpdateRequest) -> Result<UpdateReport, String> {
        let db_path = resolve_snapshot_db(&self.data_dir, None);
        let logs = Arc::new(Mutex::new(Vec::new()));
        let sink = logs.clone();
        let progress = self.progress.clone();
        let log = move |line: &str| {
            sink.lock().unwrap().push(line.to_string());
            if let Some(progress) = &progress {
                progress(line);
            }
        };
        let source = match data_source::resolve_async(self.network.as_ref(), &self.data_dir).await {
            Ok(source) => source,
            Err(message) => return Ok(failed_report(&request.service_date, &logs, &message)),
        };
        let source_line = format!("数据源：{}", source.config.summary());
        logs.lock().unwrap().push(source_line.clone());
        if let Some(progress) = &self.progress {
            progress(&source_line);
        }
        let prepared = match source.config.preferred_update() {
            Some(PreferredUpdate::Lulutong(lulutong)) => {
                match prepare_update_with_source_async(
                    self.network.as_ref(),
                    &self.cache_dir,
                    &lulutong.version_url,
                    &lulutong.data_urls,
                    lulutong.sha256.as_deref(),
                    &log,
                )
                .await
                {
                    Ok(prepared) => prepared,
                    Err(message) => {
                        return Ok(failed_report(&request.service_date, &logs, &message));
                    }
                }
            }
            Some(PreferredUpdate::Package(package)) => {
                let summary = match install_package_source_async(
                    self.network.as_ref(),
                    &self.cache_dir,
                    &self.data_dir,
                    package,
                    &log,
                )
                .await
                {
                    Ok(summary) => summary,
                    Err(message) => {
                        return Ok(failed_report(&request.service_date, &logs, &message));
                    }
                };
                let train_count = tokio::fs::read_to_string(self.data_dir.join(TIMETABLE_FILE))
                    .await
                    .map(|text| count_timetable_file_trains(&text))
                    .unwrap_or(0);
                let mut outcome = UpdateOutcome::ok(
                    &summary.manifest.service_date,
                    train_count,
                    &summary.manifest.data_version,
                );
                outcome.message = format!(
                    "已导入完整数据包（服务日 {}）",
                    summary.manifest.service_date
                );
                return Ok(UpdateReport {
                    outcome,
                    logs: logs.lock().unwrap().clone(),
                });
            }
            None => {
                return Ok(failed_report(
                    &request.service_date,
                    &logs,
                    "数据源没有可用的更新来源",
                ));
            }
        };
        let mut staged =
            StagedSnapshotCommit::new(&request.service_date).map_err(|error| error.to_string())?;
        let mut materializer = LuLuTongMaterializer::new(
            self.cache_dir.clone(),
            self.data_dir.clone(),
            request.now_ms,
            request.include_temp,
            {
                let sink = logs.clone();
                let progress = self.progress.clone();
                move |line| {
                    sink.lock().unwrap().push(line.to_string());
                    if let Some(progress) = &progress {
                        progress(line);
                    }
                }
            },
        )
        .with_prepared(prepared);
        let mut outcome = materializer
            .materialize_all_async(
                &request.service_date,
                &mut staged,
                0,
                request.add_stations,
                self.bridge.as_ref(),
            )
            .await?;
        let sink = logs.clone();
        let now_ms = request.now_ms;
        let cache_dir = self.cache_dir.clone();
        outcome = blocking_run(self.bridge.as_ref(), move || {
            if !outcome.success {
                return Ok::<_, String>(outcome);
            }
            open_snapshots_db(&db_path).map_err(|error| error.to_string())?;
            let mut ledger =
                SqliteSnapshotLedger::open(&db_path).map_err(|error| error.to_string())?;
            match ledger.commit_staged(&mut staged, now_ms, None) {
                Ok(_) => sink.lock().unwrap().push(format!(
                    "已写入日期快照 {}（SQLite）",
                    outcome.snapshot_date
                )),
                Err(error) => {
                    let message = format!("写入日期快照失败：{error:#}");
                    sink.lock().unwrap().push(format!("更新失败：{message}"));
                    outcome = UpdateOutcome::failed("", UpdateFailure::Unknown, &message);
                    return Ok(outcome);
                }
            }
            match SqliteIdentityStore::open(&db_path)
                .and_then(|store| import_station_codes_from_runtime(&store, &cache_dir, now_ms))
            {
                Ok(imported) if imported > 0 => sink
                    .lock()
                    .unwrap()
                    .push(format!("已记录 {imported} 个站名电报码")),
                Ok(_) => {}
                Err(error) => sink
                    .lock()
                    .unwrap()
                    .push(format!("站码导入失败（不影响更新）：{error}")),
            }
            Ok(outcome)
        })
        .await??;
        let logs = logs.lock().unwrap().clone();
        Ok(UpdateReport { outcome, logs })
    }
}

fn failed_report(
    service_date: &str,
    logs: &Arc<Mutex<Vec<String>>>,
    message: &str,
) -> UpdateReport {
    logs.lock().unwrap().push(format!("更新失败：{message}"));
    UpdateReport {
        outcome: UpdateOutcome::failed(service_date, UpdateFailure::Network, message),
        logs: logs.lock().unwrap().clone(),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::io::Write;
    use std::path::{Path, PathBuf};

    use async_trait::async_trait;

    use super::*;
    const NOW: i64 = 1_798_761_600_000; // 2026-12-01T00:00:00Z

    struct ScriptedNetwork {
        source: String,
        version: String,
        downloads: BTreeMap<String, Vec<u8>>,
    }

    #[async_trait]
    impl AsyncUpdateBridge for ScriptedNetwork {
        async fn fetch_text(&self, url: &str) -> Result<String, String> {
            if url.ends_with("source.json") {
                Ok(self.source.clone())
            } else {
                Ok(self.version.clone())
            }
        }

        async fn download(
            &self,
            url: &str,
            target: &Path,
        ) -> Result<crate::lulutong_update::DownloadReceipt, String> {
            let bytes = self
                .downloads
                .get(url)
                .ok_or_else(|| "没有配置下载内容".to_string())?;
            tokio::fs::write(target, bytes)
                .await
                .map_err(|error| error.to_string())?;
            Ok(crate::lulutong_update::DownloadReceipt {
                status: 200,
                bytes: bytes.len() as u64,
            })
        }
    }

    fn temp_root(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "yizhuan-runner-{label}-{}-{}",
            std::process::id(),
            jiff::Timestamp::now().as_millisecond()
        ));
        let _ = std::fs::remove_dir_all(&root);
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

    fn runtime_zip() -> Vec<u8> {
        let mut bucket = Vec::new();
        bucket.extend_from_slice(&encode_u16_255(0));
        let mut payload = vec![0u8; 15];
        payload[13..15].copy_from_slice(&encode_u16_255(2));
        payload[3..7].copy_from_slice(&encode_u32_base128(20261201));
        payload[7..11].copy_from_slice(&encode_u32_base128(20261231));
        payload[11..13].copy_from_slice(&encode_u16_255(9));
        bucket.extend_from_slice(&payload);
        for station_index in [0u16, 1u16] {
            bucket.extend_from_slice(&encode_u16_255(station_index));
            bucket.extend_from_slice(&[8, 0, 5, 0, 0]);
        }

        let mut cancellation = Vec::new();
        cancellation.extend_from_slice(&encode_u16_255(0));
        cancellation.extend_from_slice(&encode_u16_255(16384));
        cancellation.push(1);
        cancellation.push(1);
        cancellation.extend_from_slice(&encode_u32_base128(20261201));
        cancellation.extend_from_slice(&encode_u32_base128(20261231));

        let mut platform = 1i32.to_be_bytes().to_vec();
        platform.extend_from_slice(&0i32.to_be_bytes());
        platform.extend_from_slice(&0i32.to_be_bytes());
        platform.push(1);
        platform.push(b'3');

        let mut bytes = Vec::new();
        {
            let mut writer = zip::ZipWriter::new(std::io::Cursor::new(&mut bytes));
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            for (name, content) in [
                ("T.I", index_bytes(&["G1"])),
                ("S.I", index_bytes(&["甲站", "乙站"])),
                ("T.RULE", Vec::new()),
                ("T0.DAT", bucket),
                ("sch.dat", cancellation),
                ("plat.dat", platform),
                ("ver.txt", b"20261205".to_vec()),
            ] {
                writer.start_file(name, options).unwrap();
                writer.write_all(&content).unwrap();
            }
            writer.finish().unwrap();
        }
        bytes
    }

    #[tokio::test]
    async fn updates_from_incremental_source_and_commits_snapshot() {
        let root = temp_root("incremental");
        let data_dir = root.join("data");
        let cache_dir = root.join("cache");
        let source_url = "http://example.test/source.json";
        data_source::save_url_async(&data_source::path_for_data_dir(&data_dir), source_url)
            .await
            .unwrap();

        let network = Arc::new(ScriptedNetwork {
            source: r#"{
              "schema": 2,
              "lulutong": {
                "versionUrl": "http://example.test/android.ver",
                "dataUrls": ["http://example.test/an.db.zip"]
              }
            }"#
            .to_string(),
            version: r#""version":{"data":"20261205"},"dataUrl":["http://example.test/an.db.zip"]"#
                .to_string(),
            downloads: BTreeMap::from([(
                "http://example.test/an.db.zip".to_string(),
                runtime_zip(),
            )]),
        });
        let progress = Arc::new(Mutex::new(Vec::new()));
        let progress_sink = progress.clone();
        let runner = LocalUpdateRunner::with_tokio_pool(data_dir.clone(), cache_dir)
            .with_network(network)
            .with_progress(Arc::new(move |line: &str| {
                progress_sink.lock().unwrap().push(line.to_string());
            }));
        let report = runner
            .update(&UpdateRequest {
                service_date: "2026-12-02".to_string(),
                include_temp: false,
                add_stations: true,
                now_ms: NOW,
            })
            .await
            .unwrap();

        assert!(report.outcome.success, "{}", report.outcome.message);
        assert_eq!(report.outcome.service_date, "2026/12/02");
        assert_eq!(report.outcome.train_count, 1);
        assert!(data_dir.join("snapshots.db").is_file());
        let timetable = tokio::fs::read_to_string(data_dir.join("列车时刻表.txt"))
            .await
            .unwrap();
        assert!(timetable.contains("G1"));
        for name in [
            "车次双编号.txt",
            "站台信息.txt",
            "全国火车站列表.txt",
            "火车站经纬度.txt",
        ] {
            let path = data_dir.join(name);
            assert!(path.is_file(), "首次更新应生成 {name}");
            assert!(
                tokio::fs::metadata(&path).await.unwrap().len() > 0,
                "首次更新生成的 {name} 不应为空"
            );
        }
        assert!(
            report
                .logs
                .iter()
                .any(|line| line.contains("已写入日期快照"))
        );
        assert!(
            progress
                .lock()
                .unwrap()
                .iter()
                .any(|line| line.contains("正在检查"))
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn reports_missing_source_without_touching_network() {
        let root = temp_root("missing-source");
        let runner = LocalUpdateRunner::with_tokio_pool(root.join("data"), root.join("cache"));
        let report = runner
            .update(&UpdateRequest {
                service_date: "2026-12-02".to_string(),
                include_temp: false,
                add_stations: false,
                now_ms: NOW,
            })
            .await
            .unwrap();

        assert!(!report.outcome.success);
        assert!(report.outcome.message.contains("未配置数据源"));
        let _ = std::fs::remove_dir_all(root);
    }
}
