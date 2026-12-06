//! 查询级搜索编排：先按查询补全，再搜索，结果不足时补换乘段。

use std::path::Path;

use anyhow::{Result, bail};
use train_core::{
    DEFAULT_TRANSFER_MAX_HUBS, DEFAULT_TRANSFER_MAX_JOURNEYS, DiscoverTransferOptions,
    DiscoverWindowResult, Journey, MultiResult, SearchOutcome, SplitResult, Timetable,
};

use crate::data::LoadedData;
use crate::data_source::load_cached_origins;
use crate::search_discovery::{QueryDiscovery, QueryDiscoveryPort};
use crate::snapshots::resolve_snapshot_db;

pub fn validate_discovery_budget(budget: usize) -> Result<()> {
    if budget > 8 {
        bail!("--discover-budget 需要在 0–8 之间，收到 {budget}");
    }
    Ok(())
}

/// 搜索命令的补全适配器；没有日期、显式关闭或数据库不存在时不启用。
pub fn open_query_discovery(
    data_dir: &Path,
    db: Option<&Path>,
    date: Option<&str>,
    no_discover: bool,
    budget: usize,
    from_id: usize,
    to_id: usize,
) -> Option<QueryDiscovery> {
    if no_discover || budget == 0 || date.is_none() || from_id == to_id {
        return None;
    }
    let db_path = resolve_snapshot_db(data_dir, db);
    if !db_path.is_file() {
        return None;
    }
    let runtime_dir = crate::data::resolve_snapshot_cache_dir(None).join("runtime");
    let now_ms = jiff::Timestamp::now().as_millisecond();
    let origins = load_cached_origins(data_dir).unwrap_or_else(|error| {
        eprintln!("读取在线入口失败，按查询补全将不访问 12306：{error}");
        Default::default()
    });
    match QueryDiscovery::open(&db_path, &runtime_dir, budget, now_ms, origins) {
        Ok(discovery) => Some(discovery),
        Err(error) => {
            eprintln!("按查询补全不可用（不影响搜索）：{error}");
            None
        }
    }
}

pub fn log_discovery_result(label: &str, result: &DiscoverWindowResult) {
    if result.created + result.updated > 0 {
        eprintln!(
            "[补全] {label} {} {}→{}：新增 {} 趟、更新 {} 趟",
            result.service_date, result.from, result.to, result.created, result.updated
        );
    } else if result.reason.contains("失败") {
        eprintln!("[补全] {label} {}：{}", result.service_date, result.reason);
    }
}

pub struct SearchRun<D> {
    pub data: LoadedData,
    pub outcome: D,
    pub pending: usize,
}

/// 各搜索模式的输出都能取出一组用于换乘补全的行程。
pub trait SearchJourneys {
    fn journeys(&self) -> &[Journey];

    /// 合并快照同步提示；没有 stale 文本的结果保持原样。
    fn merge_stale_notice(&mut self, _notice: &str) {}
}

impl SearchJourneys for Vec<Journey> {
    fn journeys(&self) -> &[Journey] {
        self
    }
}

impl SearchJourneys for MultiResult {
    fn journeys(&self) -> &[Journey] {
        &self.journeys
    }
}

impl SearchJourneys for SplitResult {
    fn journeys(&self) -> &[Journey] {
        &self.journeys
    }
}

impl SearchJourneys for SearchOutcome {
    fn journeys(&self) -> &[Journey] {
        &self.journeys
    }

    fn merge_stale_notice(&mut self, notice: &str) {
        if !self.stale_notice.is_empty() && !notice.is_empty() {
            self.stale_notice = format!("{} {}", self.stale_notice, notice);
        }
    }
}

pub struct DiscoveryRequest<'a, P: ?Sized> {
    pub port: Option<&'a mut P>,
    pub service_date: Option<&'a str>,
    pub budget: usize,
    pub from_name: &'a str,
    pub to_name: &'a str,
}

/// 查询级补全流程：直达发现 → 首次搜索 → 结果不足时补换乘段 → 有变化再搜一次。
///
/// 补全、统计与重新载入失败都只写日志；搜索本身失败才向上返回。
pub fn run_search_with_discovery<P, D, R, S>(
    request: DiscoveryRequest<'_, P>,
    initial: LoadedData,
    reload: R,
    search: S,
) -> Result<SearchRun<D>>
where
    P: QueryDiscoveryPort + ?Sized,
    D: SearchJourneys,
    R: FnMut() -> Result<LoadedData>,
    S: FnMut(&Timetable) -> Result<D>,
{
    run_search_with_discovery_policy(request, initial, reload, search, true)
}

/// 与 [`run_search_with_discovery`] 相同，但允许调用方在快照同步失败且
/// 没有本地基线时跳过直达补全；换乘段补全仍按首次搜索结果决定。
pub fn run_search_with_discovery_policy<P, D, R, S>(
    request: DiscoveryRequest<'_, P>,
    initial: LoadedData,
    mut reload: R,
    mut search: S,
    direct_allowed: bool,
) -> Result<SearchRun<D>>
where
    P: QueryDiscoveryPort + ?Sized,
    D: SearchJourneys,
    R: FnMut() -> Result<LoadedData>,
    S: FnMut(&Timetable) -> Result<D>,
{
    let DiscoveryRequest {
        port: discovery,
        service_date,
        budget: discovery_budget,
        from_name,
        to_name,
    } = request;
    let mut data = initial;
    let mut pending = 0usize;
    let (Some(discovery), Some(service_date)) = (discovery, service_date) else {
        let outcome = search(&data.timetable)?;
        return Ok(SearchRun {
            data,
            outcome,
            pending,
        });
    };

    if direct_allowed {
        match discovery.direct(service_date, from_name, to_name) {
            Ok(result) => {
                pending += result.remaining;
                log_discovery_result("按查询补全", &result);
                if result.created + result.updated > 0 {
                    match reload() {
                        Ok(next) => data = next,
                        Err(error) => eprintln!("补全后重新载入失败（不影响搜索）：{error}"),
                    }
                }
            }
            Err(error) => eprintln!("按查询补全失败（不影响搜索）：{error}"),
        }
    }

    let mut outcome = search(&data.timetable)?;
    let planning_count = outcome.journeys().len();
    if (1..=DEFAULT_TRANSFER_MAX_JOURNEYS).contains(&planning_count) {
        let plans_before = planning_count;
        let per_hub_budget = discovery_budget.div_ceil(DEFAULT_TRANSFER_MAX_HUBS).max(1);
        let transfer_result = {
            let station_name = |id: usize| data.timetable.station_name(id).to_string();
            let exclude = vec![from_name.to_string()];
            let options = DiscoverTransferOptions {
                to: to_name,
                journeys: outcome.journeys(),
                station_name: &station_name,
                max_hubs: Some(DEFAULT_TRANSFER_MAX_HUBS),
                per_hub_budget: Some(per_hub_budget as i64),
                exclude: &exclude,
            };
            discovery.transfer(&options)
        };
        match transfer_result {
            Ok(transfer) => {
                pending += transfer.remaining;
                for result in &transfer.results {
                    log_discovery_result("按查询补全换乘段", result);
                }
                let mut plans_after = plans_before;
                if transfer.changed {
                    match reload() {
                        Ok(next) => {
                            data = next;
                            outcome = search(&data.timetable)?;
                            plans_after = outcome.journeys().len();
                        }
                        Err(error) => eprintln!("补全后重新载入失败（不影响搜索）：{error}"),
                    }
                }
                if !transfer.results.is_empty()
                    && let Err(error) = discovery.record_plan_effect(
                        service_date,
                        from_name,
                        to_name,
                        plans_before,
                        plans_after,
                    )
                {
                    eprintln!("换乘段规划效果写入失败（不影响搜索）：{error}");
                }
            }
            Err(error) => eprintln!("换乘段补全失败（不影响搜索）：{error}"),
        }
    }

    Ok(SearchRun {
        data,
        outcome,
        pending,
    })
}
