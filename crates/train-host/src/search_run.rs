//! 跨 adapter 的搜索编排：快照同步、数据装载、站点解析、补全、搜索与提示合并。
//!
//! 各外壳只负责解码请求、构造搜索参数和呈现结果；这里统一处理快照同步、
//! 日期窗口装载、站点解析、按查询补全以及 stale/notice 合并。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::Mutex;

use anyhow::{Result, anyhow, bail};
use train_core::{
    DEFAULT_TRANSFER_MAX_HUBS, DEFAULT_TRANSFER_MAX_JOURNEYS, SnapshotSyncReport, StoppedVerifier,
    Timetable, collect_transfer_targets, discovery_notice, resolve_station,
};

use crate::blocking::{BlockingBridge, run as blocking_run};
use crate::data::{LoadedData, load_search_data};
use crate::search::{
    DiscoveryRequest, SearchJourneys, log_discovery_result, run_search_with_discovery_policy,
};
use crate::search_discovery::{AsyncQueryDiscoveryPort, QueryDiscoveryPort};

pub const DEFAULT_SERVICE_SNAPSHOT_BUDGET: usize = 2;
pub const DEFAULT_SEARCH_SYNC_RETRY_MS: i64 = 10 * 60 * 1000;

#[derive(Debug, Clone)]
pub struct SearchSettings {
    pub discover_missing: bool,
    pub discovery_budget: usize,
    pub snapshot_budget: usize,
    pub sync_retry_ms: i64,
}

impl Default for SearchSettings {
    fn default() -> Self {
        Self {
            discover_missing: true,
            discovery_budget: 4,
            snapshot_budget: DEFAULT_SERVICE_SNAPSHOT_BUDGET,
            sync_retry_ms: DEFAULT_SEARCH_SYNC_RETRY_MS,
        }
    }
}

impl SearchSettings {
    pub fn from_env() -> Self {
        Self {
            discover_missing: std::env::var("TRAIN_DISCOVERY")
                .map(|value| value != "0")
                .unwrap_or(true),
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone)]
pub struct SnapshotSyncRequest {
    pub travel_date: String,
    pub days: i32,
    pub budget: usize,
    pub now_ms: i64,
    pub force: bool,
}

/// 可注入的同步入口；测试用它替换真实网络。
pub trait SnapshotSyncRunner: Send + Sync {
    fn has(&self, service_date: &str) -> bool;
    /// 快照存在且仍在 TTL 内；默认只判断存在，兼容只关心“有没有”的调用方。
    fn is_fresh(&self, service_date: &str, _now_ms: i64) -> bool {
        self.has(service_date)
    }
    fn sync(&self, request: &SnapshotSyncRequest) -> Result<SnapshotSyncReport, String>;
}

/// 服务端使用的异步快照入口；`has`/`is_fresh` 由调用方放到阻塞桥执行。
#[async_trait::async_trait]
pub trait AsyncSnapshotSyncRunner: Send + Sync {
    fn has(&self, service_date: &str) -> bool;
    fn is_fresh(&self, service_date: &str, _now_ms: i64) -> bool {
        self.has(service_date)
    }
    async fn sync(&self, request: SnapshotSyncRequest) -> Result<SnapshotSyncReport, String>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncStatus {
    Noop,
    Fresh,
    Synced,
    Failed,
}

#[derive(Debug, Clone)]
pub struct SyncOutcome {
    pub status: SyncStatus,
    pub notice: String,
    pub report: Option<SnapshotSyncReport>,
}

impl SyncOutcome {
    fn noop() -> Self {
        Self {
            status: SyncStatus::Noop,
            notice: String::new(),
            report: None,
        }
    }
}

/// 每次查询需要的补全与核验端口；测试可以注入脚本化实现。
pub trait SearchPorts: Send + Sync {
    fn discovery(
        &self,
        service_date: &str,
        from_id: usize,
        to_id: usize,
    ) -> Option<Box<dyn QueryDiscoveryPort + Send>>;
    fn discovery_async(
        &self,
        _service_date: &str,
        _from_id: usize,
        _to_id: usize,
    ) -> Option<Box<dyn AsyncQueryDiscoveryPort + Send>> {
        None
    }
    fn verifier(&self) -> Option<Box<dyn StoppedVerifier + Send>>;
    fn verifier_async(&self) -> Option<AsyncVerifierPort> {
        None
    }
}

/// 异步开行核验的进度；搜索轮次据此决定是否重跑。
#[derive(Debug, Clone, Copy, Default)]
pub struct VerificationProgress {
    /// 本轮真正发往 12306 的车次数。
    pub checked: usize,
    /// 本轮从缓存或网络得到结果的车次数。
    pub resolved: usize,
    /// 是否出现了会影响候选集的停运/未确认状态。
    pub changed: bool,
    /// 停运车次是否已超过既有 120 条上限。
    pub stopped_limit_reached: bool,
}

#[async_trait::async_trait]
pub trait AsyncPendingVerifier: Send {
    async fn resolve_pending(&mut self) -> VerificationProgress;
}

pub struct AsyncVerifierPort {
    pub verifier: Box<dyn StoppedVerifier + Send>,
    pub pending: Box<dyn AsyncPendingVerifier>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StationPolicy {
    Optional,
    Required,
}

#[derive(Clone, Copy)]
pub struct SnapshotSyncConfig<'a> {
    pub runner: &'a dyn SnapshotSyncRunner,
    pub failures: &'a Mutex<HashMap<String, i64>>,
    pub retry_ms: i64,
    pub budget: usize,
}

pub struct SearchRunRequest<'a> {
    pub data_dir: &'a Path,
    pub db: Option<&'a Path>,
    pub service_date: Option<&'a str>,
    pub max_arrival_days: i32,
    pub from: &'a str,
    pub to: &'a str,
    pub station_policy: StationPolicy,
    pub discovery_budget: usize,
    pub ports: Option<&'a dyn SearchPorts>,
    pub sync: Option<SnapshotSyncConfig<'a>>,
}

pub struct SearchRunContext<'a, 'v> {
    pub from_name: &'a str,
    pub to_name: &'a str,
    pub initial_from: Option<usize>,
    pub initial_to: Option<usize>,
    pub verifier: Option<&'v mut dyn StoppedVerifier>,
}

pub struct SearchRunResult<D> {
    pub data: LoadedData,
    pub outcome: D,
    pub from_name: String,
    pub to_name: String,
    pub discovery_notice: String,
    pub sync: SyncOutcome,
}

/// 执行一次完整搜索。`prepare` 在首次补全前基于初始数据构造引擎参数；
/// `search` 在每次搜索（含补全后重载）时执行。
pub fn run<D, O, P, S>(
    request: SearchRunRequest<'_>,
    prepare: P,
    mut search: S,
) -> Result<SearchRunResult<D>>
where
    D: SearchJourneys,
    P: FnOnce(&LoadedData, &SearchRunContext<'_, '_>) -> Result<O>,
    S: FnMut(&Timetable, &mut O, &mut SearchRunContext<'_, '_>) -> Result<D>,
{
    let sync_outcome = request.sync.map(|sync| {
        prepare_snapshot(
            sync.runner,
            sync.failures,
            sync.retry_ms,
            request.service_date.unwrap_or(""),
            request.max_arrival_days,
            sync.budget,
        )
    });
    let initial = load_search_data(
        request.data_dir,
        request.service_date,
        request.db,
        request.max_arrival_days,
    )?;
    let initial_from = resolve_station(&initial.timetable, request.from);
    let initial_to = resolve_station(&initial.timetable, request.to);
    if request.station_policy == StationPolicy::Required {
        if initial_from.is_none() {
            bail!("找不到出发站：{}", request.from.trim());
        }
        if initial_to.is_none() {
            bail!("找不到目的站：{}", request.to.trim());
        }
    }
    let from_name = station_name(&initial, initial_from, request.from);
    let to_name = station_name(&initial, initial_to, request.to);
    let context = SearchRunContext {
        from_name: &from_name,
        to_name: &to_name,
        initial_from,
        initial_to,
        verifier: None,
    };
    let mut prepared = prepare(&initial, &context)?;

    let can_discover = request.service_date.is_some()
        && matches!((initial_from, initial_to), (Some(from), Some(to)) if from != to);
    let mut discovery = if can_discover {
        request.ports.and_then(|ports| {
            ports.discovery(
                request.service_date.unwrap_or_default(),
                initial_from.unwrap_or_default(),
                initial_to.unwrap_or_default(),
            )
        })
    } else {
        None
    };
    let mut verifier = request.ports.and_then(|ports| ports.verifier());
    let direct_allowed = match (sync_outcome.as_ref(), request.service_date) {
        (Some(sync), Some(date)) if sync.status == SyncStatus::Failed => {
            request.sync.is_some_and(|config| config.runner.has(date))
        }
        (Some(sync), _) => sync.status != SyncStatus::Failed,
        (None, _) => true,
    };

    let reload_dir = request.data_dir.to_path_buf();
    let reload_date = request.service_date.map(str::to_string);
    let reload_db = request.db.map(Path::to_path_buf);
    let max_arrival_days = request.max_arrival_days;
    let run = run_search_with_discovery_policy(
        DiscoveryRequest {
            port: discovery.as_deref_mut(),
            service_date: request.service_date,
            budget: request.discovery_budget,
            from_name: &from_name,
            to_name: &to_name,
        },
        initial,
        move || {
            load_search_data(
                &reload_dir,
                reload_date.as_deref(),
                reload_db.as_deref(),
                max_arrival_days,
            )
        },
        |data| {
            let mut context = SearchRunContext {
                from_name: &from_name,
                to_name: &to_name,
                initial_from,
                initial_to,
                verifier: verifier
                    .as_mut()
                    .map(|value| value.as_mut() as &mut dyn StoppedVerifier),
            };
            search(data, &mut prepared, &mut context)
        },
        direct_allowed,
    )?;

    let mut outcome = run.outcome;
    if let Some(sync) = &sync_outcome {
        outcome.merge_stale_notice(&sync.notice);
    }
    Ok(SearchRunResult {
        data: run.data,
        outcome,
        from_name,
        to_name,
        discovery_notice: discovery_notice(run.pending as i64),
        sync: sync_outcome.unwrap_or_else(SyncOutcome::noop),
    })
}

/// 与 TypeScript `SearchRunner.prepareSnapshot` 对齐：缺失或过期才同步，失败后退避。
pub fn prepare_snapshot(
    runner: &dyn SnapshotSyncRunner,
    failures: &Mutex<HashMap<String, i64>>,
    retry_ms: i64,
    service_date: &str,
    days: i32,
    budget: usize,
) -> SyncOutcome {
    if service_date.is_empty() {
        return SyncOutcome::noop();
    }
    let now_ms = jiff::Timestamp::now().as_millisecond();
    if runner.is_fresh(service_date, now_ms) {
        return SyncOutcome {
            status: SyncStatus::Fresh,
            notice: String::new(),
            report: None,
        };
    }
    if let Some(failed_at) = failures.lock().unwrap().get(service_date).copied()
        && now_ms - failed_at < retry_ms
    {
        return failed_outcome(service_date);
    }
    let request = SnapshotSyncRequest {
        travel_date: service_date.to_string(),
        days,
        budget,
        now_ms,
        force: false,
    };
    match runner.sync(&request) {
        Ok(report) if runner.has(service_date) => {
            failures.lock().unwrap().remove(service_date);
            SyncOutcome {
                status: SyncStatus::Synced,
                notice: String::new(),
                report: Some(report),
            }
        }
        Ok(_) => {
            failures
                .lock()
                .unwrap()
                .insert(service_date.to_string(), now_ms);
            failed_outcome(service_date)
        }
        Err(error) => {
            eprintln!("快照同步失败 {service_date}：{error}");
            failures
                .lock()
                .unwrap()
                .insert(service_date.to_string(), now_ms);
            failed_outcome(service_date)
        }
    }
}

/// 异步版快照准备：SQLite 检查走阻塞桥，联网同步直接 `await`。
pub async fn prepare_snapshot_async(
    runner: Arc<dyn AsyncSnapshotSyncRunner>,
    failures: Arc<Mutex<HashMap<String, i64>>>,
    retry_ms: i64,
    service_date: &str,
    days: i32,
    budget: usize,
    bridge: Arc<dyn BlockingBridge>,
) -> SyncOutcome {
    if service_date.is_empty() {
        return SyncOutcome::noop();
    }
    let now_ms = jiff::Timestamp::now().as_millisecond();
    let fresh = {
        let runner = Arc::clone(&runner);
        let service_date = service_date.to_string();
        blocking_run(bridge.as_ref(), move || {
            runner.is_fresh(&service_date, now_ms)
        })
        .await
        .unwrap_or(false)
    };
    if fresh {
        return SyncOutcome {
            status: SyncStatus::Fresh,
            notice: String::new(),
            report: None,
        };
    }
    if let Some(failed_at) = failures.lock().unwrap().get(service_date).copied()
        && now_ms - failed_at < retry_ms
    {
        return failed_outcome(service_date);
    }
    let request = SnapshotSyncRequest {
        travel_date: service_date.to_string(),
        days,
        budget,
        now_ms,
        force: false,
    };
    match runner.sync(request).await {
        Ok(report) => {
            let has = {
                let runner = Arc::clone(&runner);
                let service_date = service_date.to_string();
                blocking_run(bridge.as_ref(), move || runner.has(&service_date))
                    .await
                    .unwrap_or(false)
            };
            if has {
                failures.lock().unwrap().remove(service_date);
                SyncOutcome {
                    status: SyncStatus::Synced,
                    notice: String::new(),
                    report: Some(report),
                }
            } else {
                failures
                    .lock()
                    .unwrap()
                    .insert(service_date.to_string(), now_ms);
                failed_outcome(service_date)
            }
        }
        Err(error) => {
            eprintln!("快照同步失败 {service_date}：{error}");
            failures
                .lock()
                .unwrap()
                .insert(service_date.to_string(), now_ms);
            failed_outcome(service_date)
        }
    }
}

fn failed_outcome(service_date: &str) -> SyncOutcome {
    SyncOutcome {
        status: SyncStatus::Failed,
        notice: format!("自动补全 {service_date} 的时刻表未成功。"),
        report: None,
    }
}

fn station_name(data: &LoadedData, id: Option<usize>, fallback: &str) -> String {
    id.map(|id| data.timetable.station_name(id).to_string())
        .unwrap_or_else(|| fallback.to_string())
}

pub struct AsyncSnapshotSyncConfig {
    pub runner: Arc<dyn AsyncSnapshotSyncRunner>,
    pub failures: Arc<Mutex<HashMap<String, i64>>>,
    pub retry_ms: i64,
    pub budget: usize,
}

/// 异步搜索入口使用自有输入，便于把装载、准备与搜索放到阻塞桥。
pub struct AsyncSearchRunRequest {
    pub data_dir: PathBuf,
    pub db: Option<PathBuf>,
    pub service_date: Option<String>,
    pub max_arrival_days: i32,
    pub from: String,
    pub to: String,
    pub station_policy: StationPolicy,
    pub discovery_budget: usize,
    pub ports: Option<Arc<dyn SearchPorts>>,
    pub sync: Option<AsyncSnapshotSyncConfig>,
    pub bridge: Arc<dyn BlockingBridge>,
}

struct InitialRun<O> {
    data: LoadedData,
    prepared: O,
    from_name: String,
    to_name: String,
    initial_from: Option<usize>,
    initial_to: Option<usize>,
    sync: Option<SyncOutcome>,
}

/// 服务端搜索编排：网络与补全直接 `await`，装载、准备和搜索走阻塞桥。
pub async fn run_async<D, O, P, S>(
    request: AsyncSearchRunRequest,
    prepare: P,
    search: S,
) -> Result<SearchRunResult<D>>
where
    D: SearchJourneys + Send + 'static,
    O: Send + 'static,
    P: for<'a, 'b> FnOnce(&LoadedData, &SearchRunContext<'a, 'b>) -> Result<O> + Send + 'static,
    S: for<'a, 'b> FnMut(&'a Timetable, &mut O, &mut SearchRunContext<'a, 'b>) -> Result<D>
        + Send
        + 'static,
{
    let sync_outcome = match request.sync.as_ref() {
        Some(sync) => Some(
            prepare_snapshot_async(
                Arc::clone(&sync.runner),
                Arc::clone(&sync.failures),
                sync.retry_ms,
                request.service_date.as_deref().unwrap_or(""),
                request.max_arrival_days,
                sync.budget,
                Arc::clone(&request.bridge),
            )
            .await,
        ),
        None => None,
    };
    let initial_task = {
        let bridge = Arc::clone(&request.bridge);
        let data_dir = request.data_dir.clone();
        let db = request.db.clone();
        let service_date = request.service_date.clone();
        let max_arrival_days = request.max_arrival_days;
        let from = request.from.clone();
        let to = request.to.clone();
        let station_policy = request.station_policy;
        blocking_run(bridge.as_ref(), move || -> Result<InitialRun<O>> {
            let initial = load_search_data(
                &data_dir,
                service_date.as_deref(),
                db.as_deref(),
                max_arrival_days,
            )?;
            let initial_from = resolve_station(&initial.timetable, &from);
            let initial_to = resolve_station(&initial.timetable, &to);
            if station_policy == StationPolicy::Required {
                if initial_from.is_none() {
                    bail!("找不到出发站：{}", from.trim());
                }
                if initial_to.is_none() {
                    bail!("找不到目的站：{}", to.trim());
                }
            }
            let from_name = station_name(&initial, initial_from, &from);
            let to_name = station_name(&initial, initial_to, &to);
            let context = SearchRunContext {
                from_name: &from_name,
                to_name: &to_name,
                initial_from,
                initial_to,
                verifier: None,
            };
            let prepared = prepare(&initial, &context)?;
            Ok(InitialRun {
                data: initial,
                prepared,
                from_name,
                to_name,
                initial_from,
                initial_to,
                sync: sync_outcome,
            })
        })
        .await
        .map_err(anyhow::Error::msg)??
    };

    let InitialRun {
        mut data,
        prepared,
        from_name,
        to_name,
        initial_from,
        initial_to,
        sync,
    } = initial_task;
    let service_date = request.service_date.as_deref();
    let can_discover = service_date.is_some()
        && matches!((initial_from, initial_to), (Some(from), Some(to)) if from != to);
    let mut discovery = if can_discover {
        request.ports.as_ref().and_then(|ports| {
            ports.discovery_async(
                service_date.unwrap_or_default(),
                initial_from.unwrap_or_default(),
                initial_to.unwrap_or_default(),
            )
        })
    } else {
        None
    };
    let (mut verifier, mut pending_verifier) = match request
        .ports
        .as_ref()
        .and_then(|ports| ports.verifier_async())
    {
        Some(port) => (Some(port.verifier), Some(port.pending)),
        None => (
            request.ports.as_ref().and_then(|ports| ports.verifier()),
            None,
        ),
    };
    let direct_allowed = match (sync.as_ref(), service_date) {
        (Some(sync), Some(date)) if sync.status == SyncStatus::Failed => {
            match request.sync.as_ref() {
                Some(config) => {
                    let runner = Arc::clone(&config.runner);
                    let date = date.to_string();
                    blocking_run(request.bridge.as_ref(), move || runner.has(&date))
                        .await
                        .unwrap_or(false)
                }
                None => false,
            }
        }
        (Some(sync), _) => sync.status != SyncStatus::Failed,
        (None, _) => true,
    };
    let mut pending = 0usize;

    if direct_allowed
        && let (Some(discovery), Some(service_date)) = (discovery.as_mut(), service_date)
    {
        match discovery.direct(service_date, &from_name, &to_name).await {
            Ok(result) => {
                pending += result.remaining;
                log_discovery_result("按查询补全", &result);
                if result.created + result.updated > 0 {
                    match reload_async(&request).await {
                        Ok(next) => data = next,
                        Err(error) => eprintln!("补全后重新载入失败（不影响搜索）：{error}"),
                    }
                }
            }
            Err(error) => eprintln!("按查询补全失败（不影响搜索）：{error}"),
        }
    }

    let search = Arc::new(Mutex::new(search));
    let (mut data, mut outcome, prepared, verifier) = search_verified(
        &request,
        Arc::clone(&search),
        data,
        prepared,
        verifier.take(),
        &mut pending_verifier,
        &from_name,
        &to_name,
        initial_from,
        initial_to,
    )
    .await?;

    if let (Some(discovery), Some(service_date)) = (discovery.as_mut(), service_date) {
        let planning_count = outcome.journeys().len();
        if (1..=DEFAULT_TRANSFER_MAX_JOURNEYS).contains(&planning_count) {
            let per_hub_budget = request
                .discovery_budget
                .div_ceil(DEFAULT_TRANSFER_MAX_HUBS)
                .max(1);
            let targets = {
                let station_name = |id: usize| data.timetable.station_name(id).to_string();
                collect_transfer_targets(
                    outcome.journeys(),
                    &station_name,
                    DEFAULT_TRANSFER_MAX_HUBS,
                )
            };
            let exclude = vec![from_name.clone()];
            match discovery
                .transfer(&targets, &to_name, per_hub_budget, &exclude)
                .await
            {
                Ok(transfer) => {
                    pending += transfer.remaining;
                    for result in &transfer.results {
                        log_discovery_result("按查询补全换乘段", result);
                    }
                    let mut plans_after = planning_count;
                    if transfer.changed {
                        match reload_async(&request).await {
                            Ok(next) => {
                                let (next_data, next_outcome, _, _) = search_verified(
                                    &request,
                                    Arc::clone(&search),
                                    next,
                                    prepared,
                                    verifier,
                                    &mut pending_verifier,
                                    &from_name,
                                    &to_name,
                                    initial_from,
                                    initial_to,
                                )
                                .await?;
                                data = next_data;
                                outcome = next_outcome;
                                plans_after = outcome.journeys().len();
                            }
                            Err(error) => eprintln!("补全后重新载入失败（不影响搜索）：{error}"),
                        }
                    }
                    if !transfer.results.is_empty()
                        && let Err(error) = discovery
                            .record_plan_effect(
                                service_date,
                                &from_name,
                                &to_name,
                                planning_count,
                                plans_after,
                            )
                            .await
                    {
                        eprintln!("换乘段规划效果写入失败（不影响搜索）：{error}");
                    }
                }
                Err(error) => eprintln!("换乘段补全失败（不影响搜索）：{error}"),
            }
        }
    }

    let mut outcome = outcome;
    if let Some(sync) = &sync {
        outcome.merge_stale_notice(&sync.notice);
    }
    Ok(SearchRunResult {
        data,
        outcome,
        from_name,
        to_name,
        discovery_notice: discovery_notice(pending as i64),
        sync: sync.unwrap_or_else(SyncOutcome::noop),
    })
}

async fn reload_async(request: &AsyncSearchRunRequest) -> Result<LoadedData> {
    let bridge = Arc::clone(&request.bridge);
    let data_dir = request.data_dir.clone();
    let db = request.db.clone();
    let service_date = request.service_date.clone();
    let max_arrival_days = request.max_arrival_days;
    blocking_run(bridge.as_ref(), move || {
        load_search_data(
            &data_dir,
            service_date.as_deref(),
            db.as_deref(),
            max_arrival_days,
        )
    })
    .await
    .map_err(anyhow::Error::msg)?
}

#[allow(clippy::too_many_arguments)]
async fn search_once<D, O, S>(
    request: &AsyncSearchRunRequest,
    search: Arc<Mutex<S>>,
    data: LoadedData,
    prepared: O,
    verifier: Option<Box<dyn StoppedVerifier + Send>>,
    from_name: &str,
    to_name: &str,
    initial_from: Option<usize>,
    initial_to: Option<usize>,
) -> Result<(LoadedData, D, O, Option<Box<dyn StoppedVerifier + Send>>)>
where
    D: Send + 'static,
    O: Send + 'static,
    S: for<'a, 'b> FnMut(&'a Timetable, &mut O, &mut SearchRunContext<'a, 'b>) -> Result<D>
        + Send
        + 'static,
{
    let bridge = Arc::clone(&request.bridge);
    let from_name = from_name.to_string();
    let to_name = to_name.to_string();
    blocking_run(bridge.as_ref(), move || -> Result<_> {
        let mut search = search.lock().map_err(|_| anyhow!("搜索闭包锁已中毒"))?;
        let mut prepared = prepared;
        let mut verifier = verifier;
        let outcome = {
            let mut context = SearchRunContext {
                from_name: &from_name,
                to_name: &to_name,
                initial_from,
                initial_to,
                verifier: verifier
                    .as_mut()
                    .map(|value| value.as_mut() as &mut dyn StoppedVerifier),
            };
            search(&data.timetable, &mut prepared, &mut context)?
        };
        Ok((data, outcome, prepared, verifier))
    })
    .await
    .map_err(anyhow::Error::msg)?
}

#[allow(clippy::too_many_arguments)]
async fn search_verified<D, O, S>(
    request: &AsyncSearchRunRequest,
    search: Arc<Mutex<S>>,
    mut data: LoadedData,
    mut prepared: O,
    mut verifier: Option<Box<dyn StoppedVerifier + Send>>,
    pending_verifier: &mut Option<Box<dyn AsyncPendingVerifier>>,
    from_name: &str,
    to_name: &str,
    initial_from: Option<usize>,
    initial_to: Option<usize>,
) -> Result<(LoadedData, D, O, Option<Box<dyn StoppedVerifier + Send>>)>
where
    D: Send + 'static,
    O: Send + 'static,
    S: for<'a, 'b> FnMut(&'a Timetable, &mut O, &mut SearchRunContext<'a, 'b>) -> Result<D>
        + Send
        + 'static,
{
    const MAX_ONLINE_ATTEMPTS: usize = 16;

    let mut attempts = 0usize;
    let mut outcome;
    loop {
        let (next_data, next_outcome, next_prepared, next_verifier) = search_once(
            request,
            Arc::clone(&search),
            data,
            prepared,
            verifier.take(),
            from_name,
            to_name,
            initial_from,
            initial_to,
        )
        .await?;
        data = next_data;
        outcome = next_outcome;
        prepared = next_prepared;
        verifier = next_verifier;

        let Some(controller) = pending_verifier.as_deref_mut() else {
            break;
        };
        let progress = controller.resolve_pending().await;
        if progress.resolved == 0 || !progress.changed {
            break;
        }
        attempts += 1;
        if attempts >= MAX_ONLINE_ATTEMPTS || progress.stopped_limit_reached {
            let (next_data, next_outcome, next_prepared, next_verifier) = search_once(
                request,
                Arc::clone(&search),
                data,
                prepared,
                verifier.take(),
                from_name,
                to_name,
                initial_from,
                initial_to,
            )
            .await?;
            data = next_data;
            outcome = next_outcome;
            prepared = next_prepared;
            verifier = next_verifier;
            break;
        }
    }
    Ok((data, outcome, prepared, verifier))
}

#[cfg(test)]
mod tests {
    use super::*;
    use train_core::{
        DiscoverTransferResult, DiscoverWindowResult, Journey, SnapshotPlanResult,
        SnapshotSyncReport, SnapshotWindow, TransferTarget,
    };

    struct FakeRunner {
        present: Mutex<bool>,
        fresh: Mutex<bool>,
        present_after_sync: bool,
        fail: bool,
        calls: Mutex<Vec<SnapshotSyncRequest>>,
    }

    impl FakeRunner {
        fn new(present: bool, present_after_sync: bool, fail: bool) -> Self {
            Self {
                present: Mutex::new(present),
                fresh: Mutex::new(present),
                present_after_sync,
                fail,
                calls: Mutex::new(Vec::new()),
            }
        }

        fn calls(&self) -> usize {
            self.calls.lock().unwrap().len()
        }
    }

    impl SnapshotSyncRunner for FakeRunner {
        fn has(&self, _service_date: &str) -> bool {
            *self.present.lock().unwrap()
        }

        fn is_fresh(&self, _service_date: &str, _now_ms: i64) -> bool {
            *self.fresh.lock().unwrap()
        }

        fn sync(&self, request: &SnapshotSyncRequest) -> Result<SnapshotSyncReport, String> {
            self.calls.lock().unwrap().push(request.clone());
            if self.fail {
                return Err("脚本化失败".to_string());
            }
            *self.present.lock().unwrap() = self.present_after_sync;
            Ok(report(&request.travel_date))
        }
    }

    fn report(service_date: &str) -> SnapshotSyncReport {
        SnapshotSyncReport {
            travel_date: service_date.to_string(),
            window: SnapshotPlanResult {
                window: SnapshotWindow {
                    travel_date: service_date.to_string(),
                    start: service_date.to_string(),
                    end: service_date.to_string(),
                    days: 0,
                    dates: Vec::new(),
                },
                entries: Vec::new(),
            },
            budget: DEFAULT_SERVICE_SNAPSHOT_BUDGET,
            refreshed: Vec::new(),
            failed: Vec::new(),
            skipped: Vec::new(),
            remaining: 0,
            identities: 0,
            entries: Vec::new(),
        }
    }

    #[derive(Default)]
    struct TestOutcome {
        journeys: Vec<Journey>,
        stale: String,
    }

    impl SearchJourneys for TestOutcome {
        fn journeys(&self) -> &[Journey] {
            &self.journeys
        }

        fn merge_stale_notice(&mut self, notice: &str) {
            if !self.stale.is_empty() && !notice.is_empty() {
                self.stale = format!("{} {}", self.stale, notice);
            }
        }
    }

    fn base_dir() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/base")
    }

    struct FailingDiscovery;

    #[async_trait::async_trait]
    impl AsyncQueryDiscoveryPort for FailingDiscovery {
        async fn direct(
            &mut self,
            _service_date: &str,
            _from: &str,
            _to: &str,
        ) -> Result<DiscoverWindowResult, String> {
            Err("大屏超时".to_string())
        }

        async fn transfer(
            &mut self,
            _targets: &[TransferTarget],
            _to: &str,
            _per_hub_budget: usize,
            _exclude: &[String],
        ) -> Result<DiscoverTransferResult, String> {
            Err("换乘大屏超时".to_string())
        }

        async fn record_plan_effect(
            &mut self,
            _service_date: &str,
            _from: &str,
            _to: &str,
            _plans_before: usize,
            _plans_after: usize,
        ) -> Result<(), String> {
            Ok(())
        }
    }

    struct FailingPorts;

    impl SearchPorts for FailingPorts {
        fn discovery(
            &self,
            _service_date: &str,
            _from_id: usize,
            _to_id: usize,
        ) -> Option<Box<dyn QueryDiscoveryPort + Send>> {
            None
        }

        fn discovery_async(
            &self,
            _service_date: &str,
            _from_id: usize,
            _to_id: usize,
        ) -> Option<Box<dyn AsyncQueryDiscoveryPort + Send>> {
            Some(Box::new(FailingDiscovery))
        }

        fn verifier(&self) -> Option<Box<dyn StoppedVerifier + Send>> {
            None
        }
    }

    fn journey() -> Journey {
        Journey {
            legs: Vec::new(),
            city_legs: Vec::new(),
            sequence: Vec::new(),
            first_dep: 0,
            arrival: 0,
            high_speed_legs: 0,
        }
    }

    #[test]
    fn offline_run_does_not_touch_ports() {
        let data_dir = base_dir();
        let result = run(
            SearchRunRequest {
                data_dir: &data_dir,
                db: None,
                service_date: None,
                max_arrival_days: 4,
                from: "北京南",
                to: "上海虹桥",
                station_policy: StationPolicy::Optional,
                discovery_budget: 4,
                ports: None,
                sync: None,
            },
            |_data, _context| Ok(()),
            |_data, _prepared, _context| Ok(TestOutcome::default()),
        )
        .unwrap();
        assert_eq!(result.from_name, "北京南");
        assert_eq!(result.to_name, "上海虹桥");
        assert!(result.discovery_notice.is_empty());
    }

    #[tokio::test]
    async fn discovery_failures_leave_search_outcome_untouched() {
        let data_dir = base_dir();
        let result = run_async::<TestOutcome, (), _, _>(
            AsyncSearchRunRequest {
                data_dir,
                db: None,
                service_date: Some("2026-12-01".to_string()),
                max_arrival_days: 4,
                from: "北京南".to_string(),
                to: "上海虹桥".to_string(),
                station_policy: StationPolicy::Optional,
                discovery_budget: 4,
                ports: Some(Arc::new(FailingPorts)),
                sync: None,
                bridge: Arc::new(crate::blocking::TokioBlockingBridge),
            },
            |_data, _context| Ok(()),
            |_data, _prepared, _context| {
                Ok(TestOutcome {
                    journeys: vec![journey()],
                    stale: String::new(),
                })
            },
        )
        .await
        .unwrap();

        assert_eq!(result.outcome.journeys.len(), 1);
        assert!(result.discovery_notice.is_empty());
    }

    #[test]
    fn failed_sync_notice_is_merged_into_outcome() {
        let data_dir = base_dir();
        let runner = FakeRunner::new(false, false, true);
        let failures = Mutex::new(HashMap::new());
        let result = run(
            SearchRunRequest {
                data_dir: &data_dir,
                db: None,
                service_date: Some("2026-12-01"),
                max_arrival_days: 4,
                from: "北京南",
                to: "上海虹桥",
                station_policy: StationPolicy::Optional,
                discovery_budget: 4,
                ports: None,
                sync: Some(SnapshotSyncConfig {
                    runner: &runner,
                    failures: &failures,
                    retry_ms: 0,
                    budget: 2,
                }),
            },
            |_data, _context| Ok(()),
            |_data, _prepared, _context| {
                Ok(TestOutcome {
                    stale: "旧提示".to_string(),
                    ..TestOutcome::default()
                })
            },
        )
        .unwrap();
        assert!(result.outcome.stale.starts_with("旧提示 自动补全"));
    }

    #[test]
    fn required_station_error_is_reported_before_search() {
        let data_dir = base_dir();
        let error = match run(
            SearchRunRequest {
                data_dir: &data_dir,
                db: None,
                service_date: None,
                max_arrival_days: 4,
                from: "不存在的站",
                to: "上海虹桥",
                station_policy: StationPolicy::Required,
                discovery_budget: 4,
                ports: None,
                sync: None,
            },
            |_data, _context| Ok(()),
            |_data, _prepared, _context| Ok(TestOutcome::default()),
        ) {
            Ok(_) => panic!("缺少车站时不应执行搜索"),
            Err(error) => error,
        };
        assert_eq!(error.to_string(), "找不到出发站：不存在的站");
    }

    #[test]
    fn existing_snapshot_skips_sync() {
        let runner = FakeRunner::new(true, true, false);
        let failures = Mutex::new(HashMap::new());
        let outcome = prepare_snapshot(&runner, &failures, 0, "2026-12-01", 4, 2);
        assert_eq!(outcome.status, SyncStatus::Fresh);
        assert!(outcome.notice.is_empty());
        assert_eq!(runner.calls(), 0);
    }

    #[test]
    fn present_but_stale_snapshot_triggers_sync() {
        let runner = FakeRunner::new(true, true, false);
        *runner.fresh.lock().unwrap() = false;
        let failures = Mutex::new(HashMap::new());
        let outcome = prepare_snapshot(&runner, &failures, 0, "2026-12-01", 4, 2);
        assert_eq!(outcome.status, SyncStatus::Synced);
        assert_eq!(runner.calls(), 1);
    }

    #[test]
    fn failed_sync_sets_notice_and_backoff() {
        let runner = FakeRunner::new(false, false, true);
        let failures = Mutex::new(HashMap::new());
        let outcome = prepare_snapshot(&runner, &failures, 60_000, "2026-12-01", 4, 2);
        assert_eq!(outcome.status, SyncStatus::Failed);
        assert!(outcome.notice.contains("2026-12-01"));
        let cached = prepare_snapshot(&runner, &failures, 60_000, "2026-12-01", 4, 2);
        assert_eq!(cached.status, SyncStatus::Failed);
        assert_eq!(runner.calls(), 1);
    }
}
