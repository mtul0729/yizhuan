//! 一键更新执行器：路由只做校验，联网、主数据写入与快照提交在这里完成。

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use train_core::{StagedSnapshotCommit, UpdateFailure, UpdateOutcome};
use train_host::lulutong_update::LuLuTongMaterializer;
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
pub trait UpdateRunner: Send + Sync {
    fn update(&self, request: &UpdateRequest) -> Result<UpdateReport, String>;
}

pub struct LocalUpdateRunner {
    data_dir: PathBuf,
    cache_dir: PathBuf,
}

impl LocalUpdateRunner {
    pub fn new(data_dir: PathBuf, cache_dir: PathBuf) -> Self {
        Self {
            data_dir,
            cache_dir,
        }
    }
}

impl UpdateRunner for LocalUpdateRunner {
    fn update(&self, request: &UpdateRequest) -> Result<UpdateReport, String> {
        let db_path = resolve_snapshot_db(&self.data_dir, None);
        let mut ledger = SqliteSnapshotLedger::open(&db_path).map_err(|error| error.to_string())?;
        let mut staged = StagedSnapshotCommit::new(&request.service_date)?;
        let logs = Arc::new(Mutex::new(Vec::new()));
        let sink = logs.clone();
        let mut materializer = LuLuTongMaterializer::new(
            self.cache_dir.clone(),
            self.data_dir.clone(),
            request.now_ms,
            request.include_temp,
            move |line| sink.lock().unwrap().push(line.to_string()),
        );
        let mut outcome = materializer.materialize_all(
            &request.service_date,
            &mut staged,
            0,
            request.add_stations,
        )?;
        if outcome.success {
            match ledger.commit_staged(&mut staged, request.now_ms, None) {
                Ok(_) => logs.lock().unwrap().push(format!(
                    "已写入日期快照 {}（SQLite）",
                    outcome.snapshot_date
                )),
                Err(error) => {
                    let message = format!("写入日期快照失败：{error}");
                    logs.lock().unwrap().push(format!("更新失败：{message}"));
                    outcome = UpdateOutcome::failed("", UpdateFailure::Unknown, &message);
                }
            }
        }
        let logs = logs.lock().unwrap().clone();
        Ok(UpdateReport { outcome, logs })
    }
}
