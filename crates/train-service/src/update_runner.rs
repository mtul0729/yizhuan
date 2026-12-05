//! 一键更新执行器：路由只做校验，联网、主数据写入与快照提交在这里完成。

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use train_core::{StagedSnapshotCommit, UpdateFailure, UpdateOutcome};
use train_host::blocking::{BlockingBridge, run as blocking_run};
use train_host::lulutong_update::{AsyncNetworkBridge, LuLuTongMaterializer, prepare_update_async};
use train_host::snapshots::{SqliteSnapshotLedger, resolve_snapshot_db};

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

/// 可注入的一键更新入口；测试用它替换真实网络与文件写入。
#[async_trait]
pub trait UpdateRunner: Send + Sync {
    async fn update(&self, request: &UpdateRequest) -> Result<UpdateReport, String>;
}

pub struct LocalUpdateRunner {
    data_dir: PathBuf,
    cache_dir: PathBuf,
    bridge: Arc<dyn BlockingBridge>,
}

impl LocalUpdateRunner {
    pub fn new(data_dir: PathBuf, cache_dir: PathBuf, bridge: Arc<dyn BlockingBridge>) -> Self {
        Self {
            data_dir,
            cache_dir,
            bridge,
        }
    }
}

#[async_trait]
impl UpdateRunner for LocalUpdateRunner {
    async fn update(&self, request: &UpdateRequest) -> Result<UpdateReport, String> {
        let db_path = resolve_snapshot_db(&self.data_dir, None);
        let logs = Arc::new(Mutex::new(Vec::new()));
        let sink = logs.clone();
        let log = move |line: &str| sink.lock().unwrap().push(line.to_string());
        let prepared = match prepare_update_async(&AsyncNetworkBridge, &self.cache_dir, &log).await
        {
            Ok(prepared) => prepared,
            Err(message) => {
                logs.lock().unwrap().push(format!("更新失败：{message}"));
                return Ok(UpdateReport {
                    outcome: UpdateOutcome::failed(
                        &request.service_date,
                        UpdateFailure::Network,
                        &message,
                    ),
                    logs: logs.lock().unwrap().clone(),
                });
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
                move |line| sink.lock().unwrap().push(line.to_string())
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
        outcome = blocking_run(self.bridge.as_ref(), move || {
            if !outcome.success {
                return Ok::<_, String>(outcome);
            }
            let mut ledger =
                SqliteSnapshotLedger::open(&db_path).map_err(|error| error.to_string())?;
            match ledger.commit_staged(&mut staged, now_ms, None) {
                Ok(_) => sink.lock().unwrap().push(format!(
                    "已写入日期快照 {}（SQLite）",
                    outcome.snapshot_date
                )),
                Err(error) => {
                    let message = format!("写入日期快照失败：{error}");
                    sink.lock().unwrap().push(format!("更新失败：{message}"));
                    outcome = UpdateOutcome::failed("", UpdateFailure::Unknown, &message);
                }
            }
            Ok(outcome)
        })
        .await??;
        let logs = logs.lock().unwrap().clone();
        Ok(UpdateReport { outcome, logs })
    }
}
