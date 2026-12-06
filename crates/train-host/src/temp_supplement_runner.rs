//! 12306 临客 / 表外缺失车次补录：设置读取、网络请求与暂存留在 CLI 外壳。
//!
//! 候选车站与用户相关站排序由核心 `train_core::temp_supplement` 计算；这里只
//! 负责把车站大屏结果、开行状态与停站拼成快照记录，并暂存车次身份。

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use async_trait::async_trait;
use train_core::temp_supplement::{UserStationPair, build_user_pairs, plan_temp_supplement};
use train_core::{
    RunStatus, StagedSnapshotCommit, StationBoardResult, TimetableRecord, TrainIdentityRecord,
};

use crate::data_source::UpstreamOrigins;
use crate::service_status::{check_train_running, check_train_running_async};
use crate::station_board::{fetch_station_board, fetch_station_board_async};
use crate::train_stops::{fetch_train_stops, fetch_train_stops_async};

/// 临客补录需要的网络与休眠接口；测试注入脚本化实现，避免访问 12306。
pub trait TempSupplementPort: Send {
    fn discover(
        &mut self,
        runtime_dir: &Path,
        service_date: &str,
        stations: &[String],
        log: &mut dyn FnMut(&str),
    ) -> Result<StationBoardResult, String>;
    fn check_running(&mut self, code: &str, service_date: &str) -> RunStatus;
    fn fetch_stops(&mut self, train_no: &str, service_date: &str) -> Result<Vec<String>, String>;
    fn sleep_ms(&mut self, millis: u64);
}

/// 临客补录的异步网络与休眠接口；筛选与暂存规则和同步版一致。
#[async_trait]
pub trait AsyncTempSupplementPort: Send {
    async fn discover(
        &mut self,
        runtime_dir: &Path,
        service_date: &str,
        stations: &[String],
        log: &(dyn for<'a> Fn(&'a str) + Send + Sync),
    ) -> Result<StationBoardResult, String>;
    async fn check_running(&mut self, code: &str, service_date: &str) -> RunStatus;
    async fn fetch_stops(
        &mut self,
        train_no: &str,
        service_date: &str,
    ) -> Result<Vec<String>, String>;
    async fn sleep_ms(&mut self, millis: u64);
}

/// 真实网络实现：车站大屏、开行状态与单趟停站都走 12306。
pub struct NetworkTempSupplementPort {
    origins: UpstreamOrigins,
}

impl NetworkTempSupplementPort {
    pub fn new(origins: UpstreamOrigins) -> Self {
        Self { origins }
    }
}

impl TempSupplementPort for NetworkTempSupplementPort {
    fn discover(
        &mut self,
        runtime_dir: &Path,
        service_date: &str,
        stations: &[String],
        log: &mut dyn FnMut(&str),
    ) -> Result<StationBoardResult, String> {
        fetch_station_board(&self.origins, runtime_dir, service_date, stations, log)
    }

    fn check_running(&mut self, code: &str, service_date: &str) -> RunStatus {
        check_train_running(&self.origins, code, service_date)
    }

    fn fetch_stops(&mut self, train_no: &str, service_date: &str) -> Result<Vec<String>, String> {
        fetch_train_stops(&self.origins, train_no, service_date)
    }

    fn sleep_ms(&mut self, millis: u64) {
        thread::sleep(Duration::from_millis(millis));
    }
}

/// 真实异步网络实现：由调用方决定何时等待，不占用阻塞池。
pub struct AsyncNetworkTempSupplementPort {
    origins: UpstreamOrigins,
}

impl AsyncNetworkTempSupplementPort {
    pub fn new(origins: UpstreamOrigins) -> Self {
        Self { origins }
    }
}

#[async_trait]
impl AsyncTempSupplementPort for AsyncNetworkTempSupplementPort {
    async fn discover(
        &mut self,
        runtime_dir: &Path,
        service_date: &str,
        stations: &[String],
        log: &(dyn for<'a> Fn(&'a str) + Send + Sync),
    ) -> Result<StationBoardResult, String> {
        fetch_station_board_async(&self.origins, runtime_dir, service_date, stations, log).await
    }

    async fn check_running(&mut self, code: &str, service_date: &str) -> RunStatus {
        check_train_running_async(&self.origins, code, service_date).await
    }

    async fn fetch_stops(
        &mut self,
        train_no: &str,
        service_date: &str,
    ) -> Result<Vec<String>, String> {
        fetch_train_stops_async(&self.origins, train_no, service_date).await
    }

    async fn sleep_ms(&mut self, millis: u64) {
        tokio::time::sleep(Duration::from_millis(millis)).await;
    }
}

/// 读取设置中的地点对；文件缺失或损坏时返回空列表，不阻塞主同步。
pub fn read_user_pairs(data_dir: &Path) -> Vec<UserStationPair> {
    for base_dir in settings_candidates(data_dir) {
        let Ok(text) = fs::read_to_string(base_dir.join("设置.ini")) else {
            continue;
        };
        let pairs = parse_user_pairs(&text);
        if !pairs.is_empty() {
            return pairs;
        }
    }
    Vec::new()
}

/// 异步读取设置中的地点对；缺失或损坏时同样返回空列表。
pub async fn read_user_pairs_async(data_dir: &Path) -> Vec<UserStationPair> {
    for base_dir in settings_candidates(data_dir) {
        let Ok(text) = tokio::fs::read_to_string(base_dir.join("设置.ini")).await else {
            continue;
        };
        let pairs = parse_user_pairs(&text);
        if !pairs.is_empty() {
            return pairs;
        }
    }
    Vec::new()
}

fn settings_candidates(data_dir: &Path) -> Vec<PathBuf> {
    let mut candidates = vec![data_dir.to_path_buf()];
    let text = data_dir.to_string_lossy();
    let trimmed = text.trim_end_matches(['/', '\\']);
    if let Some(parent) = trimmed.strip_suffix("初始化文件") {
        let parent = parent.trim_end_matches(['/', '\\']);
        if !parent.is_empty() && parent != text {
            candidates.push(PathBuf::from(parent));
        }
    }
    candidates
}

/// 从 `设置.ini` 正文解析当前输入与历史地点对。
pub fn parse_user_pairs(text: &str) -> Vec<UserStationPair> {
    let mut from = String::new();
    let mut to = String::new();
    let mut from_history = Vec::new();
    let mut to_history = Vec::new();
    for line in text.lines() {
        let Some(eq) = line.find('=') else {
            continue;
        };
        if eq == 0 {
            continue;
        }
        let key = line[..eq].trim();
        let value = line[eq + 1..].trim();
        match key {
            "FromStation" => from = value.to_string(),
            "ToStation" => to = value.to_string(),
            "FromHistory" => from_history = split_history(value),
            "ToHistory" => to_history = split_history(value),
            _ => {}
        }
    }
    build_user_pairs(&from, &to, &from_history, &to_history)
}

fn split_history(value: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    for part in value.split('|') {
        let name = part.trim();
        if name.is_empty() || !seen.insert(name.to_string()) {
            continue;
        }
        items.push(name.to_string());
    }
    items
}

/// 按车站大屏发现结果补录不存在于路路通记录中的临客车次。
///
/// 返回新增车次数；任何单趟失败都只写日志，不影响整轮同步。
#[allow(clippy::too_many_arguments)]
pub fn supplement_temporary_trains(
    port: &mut dyn TempSupplementPort,
    runtime_dir: &Path,
    data_dir: &Path,
    service_date: &str,
    records: &mut Vec<TimetableRecord>,
    staged: &mut StagedSnapshotCommit,
    now_ms: i64,
    log: &mut dyn FnMut(&str),
) -> usize {
    let user_pairs = read_user_pairs(data_dir);
    let plan = plan_temp_supplement(records, &user_pairs);
    log(&format!(
        "车站大屏优先查询：用户相关站 {} 站、京津冀/东北 {} 站、其余 {} 站（总上限200，实际查询上限160）",
        plan.user_count, plan.region_count, plan.rest_count
    ));

    let result = match port.discover(runtime_dir, service_date, &plan.stations, log) {
        Ok(result) => result,
        Err(error) => {
            log(&format!("12306 车站大屏查询失败，跳过临客补录：{error}"));
            return 0;
        }
    };

    let identities: Vec<TrainIdentityRecord> = result
        .trains
        .iter()
        .filter(|train| !train.train_no.trim().is_empty())
        .map(|train| {
            TrainIdentityRecord::new(
                &train.code,
                service_date,
                &train.train_no,
                now_ms,
                "12306-station-board",
            )
        })
        .collect();
    let identity_count = staged.stage_identities(identities);
    if identity_count > 0 {
        log(&format!("已记录 {identity_count} 趟 12306 车次身份"));
    }

    let mut existing = plan.existing_codes;
    let mut added = 0usize;
    for train in result.trains {
        if existing.contains(&train.code) {
            continue;
        }
        if port.check_running(&train.code, service_date) != RunStatus::Running {
            continue;
        }
        let stops = match port.fetch_stops(&train.train_no, service_date) {
            Ok(stops) => stops,
            Err(error) => {
                log(&format!("12306 停站请求失败（{}）：{error}", train.code));
                continue;
            }
        };
        if stops.len() < 2 {
            continue;
        }
        records.push(TimetableRecord::new(-1, &train.code, stops));
        existing.insert(train.code);
        added += 1;
        if added.is_multiple_of(20) {
            log(&format!("已补录 {added} 趟 12306 车次 ..."));
        }
        port.sleep_ms(60);
    }
    added
}

/// 异步版临客补录：只在网络请求和限速等待处让出执行器。
#[allow(clippy::too_many_arguments)]
pub async fn supplement_temporary_trains_async(
    port: &mut dyn AsyncTempSupplementPort,
    runtime_dir: &Path,
    data_dir: &Path,
    service_date: &str,
    records: &mut Vec<TimetableRecord>,
    staged: &mut StagedSnapshotCommit,
    now_ms: i64,
    log: &(dyn for<'a> Fn(&'a str) + Send + Sync),
) -> usize {
    let user_pairs = read_user_pairs_async(data_dir).await;
    let plan = plan_temp_supplement(records, &user_pairs);
    log(&format!(
        "车站大屏优先查询：用户相关站 {} 站、京津冀/东北 {} 站、其余 {} 站（总上限200，实际查询上限160）",
        plan.user_count, plan.region_count, plan.rest_count
    ));

    let result = match port
        .discover(runtime_dir, service_date, &plan.stations, log)
        .await
    {
        Ok(result) => result,
        Err(error) => {
            log(&format!("12306 车站大屏查询失败，跳过临客补录：{error}"));
            return 0;
        }
    };

    let identities: Vec<TrainIdentityRecord> = result
        .trains
        .iter()
        .filter(|train| !train.train_no.trim().is_empty())
        .map(|train| {
            TrainIdentityRecord::new(
                &train.code,
                service_date,
                &train.train_no,
                now_ms,
                "12306-station-board",
            )
        })
        .collect();
    let identity_count = staged.stage_identities(identities);
    if identity_count > 0 {
        log(&format!("已记录 {identity_count} 趟 12306 车次身份"));
    }

    let mut existing = plan.existing_codes;
    let mut added = 0usize;
    for train in result.trains {
        if existing.contains(&train.code) {
            continue;
        }
        if port.check_running(&train.code, service_date).await != RunStatus::Running {
            continue;
        }
        let stops = match port.fetch_stops(&train.train_no, service_date).await {
            Ok(stops) => stops,
            Err(error) => {
                log(&format!("12306 停站请求失败（{}）：{error}", train.code));
                continue;
            }
        };
        if stops.len() < 2 {
            continue;
        }
        records.push(TimetableRecord::new(-1, &train.code, stops));
        existing.insert(train.code);
        added += 1;
        if added.is_multiple_of(20) {
            log(&format!("已补录 {added} 趟 12306 车次 ..."));
        }
        port.sleep_ms(60).await;
    }
    added
}

#[cfg(test)]
mod tests {
    use super::*;
    use train_core::DiscoveredTrain;

    fn temp_root(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "yizhuan-temp-{label}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&root);
        root
    }

    fn record(code: &str, stations: &[&str]) -> TimetableRecord {
        TimetableRecord::new(
            -1,
            code,
            stations
                .iter()
                .map(|station| format!("{station}\t08:00\t08:00"))
                .collect(),
        )
    }

    fn discovered(code: &str, train_no: &str) -> DiscoveredTrain {
        DiscoveredTrain {
            code: code.to_string(),
            train_no: train_no.to_string(),
            from: String::new(),
            to: String::new(),
        }
    }

    #[test]
    fn parses_current_input_and_deduplicated_history() {
        let pairs = parse_user_pairs(
            "FromStation=北京南\nToStation=上海虹桥\n\
             FromHistory=北京南|天津|天津|  \nToHistory=上海虹桥|济南西|济南西|\n",
        );
        assert_eq!(
            pairs,
            vec![
                UserStationPair {
                    from: "北京南".to_string(),
                    to: "上海虹桥".to_string(),
                },
                UserStationPair {
                    from: "天津".to_string(),
                    to: "济南西".to_string(),
                },
            ]
        );
    }

    #[test]
    fn falls_back_to_parent_of_initialization_directory() {
        let root = temp_root("settings");
        let data_dir = root.join("初始化文件");
        fs::create_dir_all(&data_dir).unwrap();
        fs::write(root.join("设置.ini"), "FromStation=甲站\nToStation=乙站\n").unwrap();
        let pairs = read_user_pairs(&data_dir);
        assert_eq!(pairs.len(), 1);
        assert_eq!(pairs[0].from, "甲站");
        assert_eq!(pairs[0].to, "乙站");
        let _ = fs::remove_dir_all(root);
    }

    struct ScriptedPort {
        trains: Vec<DiscoveredTrain>,
        running: HashSet<String>,
        stops: Vec<String>,
        slept: Vec<u64>,
    }

    impl TempSupplementPort for ScriptedPort {
        fn discover(
            &mut self,
            _runtime_dir: &Path,
            _service_date: &str,
            _stations: &[String],
            _log: &mut dyn FnMut(&str),
        ) -> Result<StationBoardResult, String> {
            Ok(StationBoardResult {
                trains: self.trains.clone(),
                queried: 0,
                by_station_name: Default::default(),
            })
        }

        fn check_running(&mut self, code: &str, _service_date: &str) -> RunStatus {
            if self.running.contains(code) {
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
            Ok(self.stops.clone())
        }

        fn sleep_ms(&mut self, millis: u64) {
            self.slept.push(millis);
        }
    }

    #[test]
    fn supplements_running_trains_and_stages_identities() {
        let root = temp_root("supplement");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("设置.ini"), "FromStation=甲站\nToStation=乙站\n").unwrap();
        let mut port = ScriptedPort {
            trains: vec![
                discovered("G1", "24000G1"),
                discovered("G9", "24000G9"),
                discovered("G3", "24000G3"),
            ],
            running: HashSet::from(["G9".to_string()]),
            stops: vec![
                "甲站\t08:00\t08:00".to_string(),
                "乙站\t10:00\t10:00".to_string(),
            ],
            slept: Vec::new(),
        };
        let mut records = vec![record("G1", &["甲站", "乙站"])];
        let mut staged = StagedSnapshotCommit::new("2026-12-02").unwrap();
        let mut lines = Vec::new();
        let added = supplement_temporary_trains(
            &mut port,
            &root,
            &root,
            "2026-12-02",
            &mut records,
            &mut staged,
            NOW,
            &mut |line: &str| lines.push(line.to_string()),
        );

        assert_eq!(added, 1);
        assert_eq!(records.len(), 2);
        assert_eq!(records[1].display_name, "G9");
        assert_eq!(port.slept, vec![60]);
        assert!(lines.iter().any(|line| line.contains("用户相关站")));

        let identities = staged.take_identities();
        assert_eq!(identities.len(), 3);
        assert_eq!(identities[0].source, "12306-station-board");
        assert_eq!(identities[0].checked_at, NOW);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn discovery_failure_is_non_fatal() {
        let root = temp_root("discovery-failure");
        fs::create_dir_all(&root).unwrap();
        struct FailingPort;
        impl TempSupplementPort for FailingPort {
            fn discover(
                &mut self,
                _runtime_dir: &Path,
                _service_date: &str,
                _stations: &[String],
                _log: &mut dyn FnMut(&str),
            ) -> Result<StationBoardResult, String> {
                Err("超时".to_string())
            }

            fn check_running(&mut self, _code: &str, _service_date: &str) -> RunStatus {
                RunStatus::Unknown
            }

            fn fetch_stops(
                &mut self,
                _train_no: &str,
                _service_date: &str,
            ) -> Result<Vec<String>, String> {
                Ok(Vec::new())
            }

            fn sleep_ms(&mut self, _millis: u64) {}
        }

        let mut records = vec![record("G1", &["甲站", "乙站"])];
        let mut staged = StagedSnapshotCommit::new("2026-12-02").unwrap();
        let mut lines = Vec::new();
        let added = supplement_temporary_trains(
            &mut FailingPort,
            &root,
            &root,
            "2026-12-02",
            &mut records,
            &mut staged,
            NOW,
            &mut |line: &str| lines.push(line.to_string()),
        );
        assert_eq!(added, 0);
        assert_eq!(records.len(), 1);
        assert!(staged.take_identities().is_empty());
        assert!(lines.iter().any(|line| line.contains("跳过临客补录")));
        let _ = fs::remove_dir_all(root);
    }

    #[derive(Default)]
    struct AsyncScriptedPort {
        trains: Vec<DiscoveredTrain>,
        running: HashSet<String>,
        stops: Vec<String>,
        calls: Vec<String>,
        slept: Vec<u64>,
    }

    #[async_trait]
    impl AsyncTempSupplementPort for AsyncScriptedPort {
        async fn discover(
            &mut self,
            _runtime_dir: &Path,
            _service_date: &str,
            _stations: &[String],
            _log: &(dyn for<'a> Fn(&'a str) + Send + Sync),
        ) -> Result<StationBoardResult, String> {
            self.calls.push("discover".to_string());
            Ok(StationBoardResult {
                trains: self.trains.clone(),
                queried: 0,
                by_station_name: Default::default(),
            })
        }

        async fn check_running(&mut self, code: &str, _service_date: &str) -> RunStatus {
            self.calls.push(format!("check:{code}"));
            if self.running.contains(code) {
                RunStatus::Running
            } else {
                RunStatus::Stopped
            }
        }

        async fn fetch_stops(
            &mut self,
            train_no: &str,
            _service_date: &str,
        ) -> Result<Vec<String>, String> {
            self.calls.push(format!("stops:{train_no}"));
            Ok(self.stops.clone())
        }

        async fn sleep_ms(&mut self, millis: u64) {
            self.calls.push(format!("sleep:{millis}"));
            self.slept.push(millis);
        }
    }

    #[tokio::test]
    async fn async_supplement_keeps_order_and_stages_identities() {
        let root = temp_root("async-supplement");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("设置.ini"), "FromStation=甲站\nToStation=乙站\n").unwrap();
        let mut port = AsyncScriptedPort {
            trains: vec![discovered("G1", "24000G1"), discovered("G9", "24000G9")],
            running: HashSet::from(["G9".to_string()]),
            stops: vec![
                "甲站\t08:00\t08:00".to_string(),
                "乙站\t10:00\t10:00".to_string(),
            ],
            ..Default::default()
        };
        let mut records = vec![record("G1", &["甲站", "乙站"])];
        let mut staged = StagedSnapshotCommit::new("2026-12-02").unwrap();
        let lines = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = lines.clone();
        let added = supplement_temporary_trains_async(
            &mut port,
            &root,
            &root,
            "2026-12-02",
            &mut records,
            &mut staged,
            NOW,
            &move |line: &str| sink.lock().unwrap().push(line.to_string()),
        )
        .await;

        assert_eq!(added, 1);
        assert_eq!(records.len(), 2);
        assert_eq!(records[1].display_name, "G9");
        assert_eq!(
            port.calls,
            vec!["discover", "check:G9", "stops:24000G9", "sleep:60"]
        );
        assert!(
            lines
                .lock()
                .unwrap()
                .iter()
                .any(|line| line.contains("用户相关站"))
        );
        let identities = staged.take_identities();
        assert_eq!(identities.len(), 2);
        assert_eq!(identities[0].source, "12306-station-board");
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn async_discovery_failure_is_non_fatal() {
        struct FailingPort;
        #[async_trait]
        impl AsyncTempSupplementPort for FailingPort {
            async fn discover(
                &mut self,
                _runtime_dir: &Path,
                _service_date: &str,
                _stations: &[String],
                _log: &(dyn for<'a> Fn(&'a str) + Send + Sync),
            ) -> Result<StationBoardResult, String> {
                Err("超时".to_string())
            }

            async fn check_running(&mut self, _code: &str, _service_date: &str) -> RunStatus {
                RunStatus::Unknown
            }

            async fn fetch_stops(
                &mut self,
                _train_no: &str,
                _service_date: &str,
            ) -> Result<Vec<String>, String> {
                Ok(Vec::new())
            }

            async fn sleep_ms(&mut self, _millis: u64) {}
        }

        let root = temp_root("async-discovery-failure");
        fs::create_dir_all(&root).unwrap();
        let mut records = vec![record("G1", &["甲站", "乙站"])];
        let mut staged = StagedSnapshotCommit::new("2026-12-02").unwrap();
        let lines = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = lines.clone();
        let added = supplement_temporary_trains_async(
            &mut FailingPort,
            &root,
            &root,
            "2026-12-02",
            &mut records,
            &mut staged,
            NOW,
            &move |line: &str| sink.lock().unwrap().push(line.to_string()),
        )
        .await;
        assert_eq!(added, 0);
        assert_eq!(records.len(), 1);
        assert!(staged.take_identities().is_empty());
        assert!(
            lines
                .lock()
                .unwrap()
                .iter()
                .any(|line| line.contains("跳过临客补录"))
        );
        let _ = fs::remove_dir_all(root);
    }

    const NOW: i64 = 1_800_000_000_000;
}
