use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::seat_rules::SeatRules;
use crate::types::{Journey, Timetable};

mod engine;
mod rules;

#[cfg(test)]
mod tests;

use engine::{
    LabelStore, SearchContext, StationIndex, add_label, assemble, expand_city, expand_round,
};
pub(crate) use rules::{BanRule, is_banned, parse_bans, pass_bed_rule_fields, type_allowed};

/// 产品默认车型；与 TypeScript `PRODUCT_SEARCH_DEFAULTS` 一致。
pub const PRODUCT_ALLOWED_TYPES: [char; 10] = ['G', 'D', 'C', 'S', 'T', 'K', 'Z', 'N', 'V', 'Y'];

#[derive(Debug, Clone)]
pub struct SearchResult {
    pub journeys: Vec<Journey>,
    pub stats: String,
}

/// 候选集合搜索的执行方式；串行仅用于基准和故障对照。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchSetExecution {
    Parallel,
    Serial,
}

/// 单个起点的搜索耗时与产出；`origin` 是时刻表内的车站 ID。
#[derive(Debug, Clone)]
pub struct OriginSearchTiming {
    pub origin: usize,
    pub elapsed: Duration,
    /// 逐轮展开（含同城松弛和标签剪枝）的总耗时。
    pub expand: Duration,
    /// 从终点标签拼装、过滤、去重和排序的总耗时。
    pub assemble: Duration,
    pub candidates: usize,
    pub journeys: usize,
}

/// 候选集合搜索报告；生产路径只消费 `result`。
#[derive(Debug)]
pub struct SearchSetReport {
    pub result: SearchResult,
    pub origins: Vec<OriginSearchTiming>,
}

/// 查询参数。默认值刻意采用产品默认，而不是引擎内部默认。
#[derive(Debug, Clone)]
pub struct SearchOptions {
    /// 空集合表示不限车型。
    pub allowed_types: HashSet<char>,
    pub depart_earliest: i32,
    pub depart_latest: i32,
    /// 出发时间不限；窗口仍取全天，仅用于结果文案。
    pub any_time: bool,
    pub arrive_earliest: i32,
    pub arrive_latest: i32,
    /// 勾选后最晚到达只匹配出发当天；与 `arrive_next_day` 互斥。
    pub arrive_same_day: bool,
    pub arrive_next_day: bool,
    pub max_arrival_days: i32,
    pub max_transfers: usize,
    pub min_transfer_minutes: i32,
    pub top_k: usize,
    /// 中间站每轮保留的标签上限；终点候选不受该上限约束，只按 `top_k` 截断。
    pub max_labels: usize,
    /// 固定查询起点（绝对分钟）；_-1_ 表示使用 `depart_earliest`。
    pub start_minutes: i32,
    /// 用户屏蔽车次：`G1-G5`、`K` 等，按车型字母 + 数字区间匹配。
    pub banned: Vec<String>,
    /// 按服务日屏蔽的稳定键：`service_date:base_train_code`。
    pub banned_schedules: HashSet<String>,
    /// 是否允许从起点同城站上车。
    pub include_same_city_at_start: bool,
    /// 是否接受目的城市任一车站，且不额外补同城接驳。
    pub include_same_city_at_destination: bool,
    /// 是否允许中途同城接驳换乘。
    pub allow_same_city_transfer: bool,
    /// 限定换乘站；首次上车不受限。
    pub restrict_transfers: bool,
    pub transfer_stations: HashSet<usize>,
    /// 必经站：任一段到站或发站经过即可。
    pub must_pass_stations: Vec<usize>,
    /// 用户原始换乘站输入，用于结果抬头展示。
    pub transfer_note: String,
    /// 卧铺规则；为空表示不启用卧铺排除。
    pub bed_rules: Option<SeatRules>,
    pub exclude_no_hard_seat: bool,
    pub exclude_all_soft_sleeper: bool,
    pub high_speed_types: HashSet<char>,
    /// 多换乘是否允许隔夜衔接。
    pub allow_overnight_transfer: bool,
    /// 是否保留快照里标记停运的车次，留给联网核验恢复。
    pub keep_cancelled: bool,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            allowed_types: PRODUCT_ALLOWED_TYPES.iter().copied().collect(),
            depart_earliest: 0,
            depart_latest: 1439,
            any_time: false,
            arrive_earliest: 0,
            arrive_latest: 1439,
            arrive_same_day: false,
            arrive_next_day: false,
            max_arrival_days: 4,
            max_transfers: 3,
            min_transfer_minutes: 15,
            top_k: 50,
            max_labels: 12,
            start_minutes: -1,
            banned: Vec::new(),
            banned_schedules: HashSet::new(),
            include_same_city_at_start: false,
            include_same_city_at_destination: false,
            allow_same_city_transfer: true,
            restrict_transfers: false,
            transfer_stations: HashSet::new(),
            must_pass_stations: Vec::new(),
            transfer_note: String::new(),
            bed_rules: None,
            exclude_no_hard_seat: false,
            exclude_all_soft_sleeper: false,
            high_speed_types: ['X', 'G', 'D', 'C', 'S'].into_iter().collect(),
            allow_overnight_transfer: false,
            keep_cancelled: false,
        }
    }
}

/// 站名解析：完整站名优先，再依次去掉「火车站 / 车站 / 站」后缀。
pub fn resolve_station(data: &Timetable, name: &str) -> Option<usize> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(id) = data.find_station(trimmed) {
        return Some(id);
    }
    for suffix in ["火车站", "车站", "站"] {
        if trimmed.len() <= suffix.len() || !trimmed.ends_with(suffix) {
            continue;
        }
        let base = trimmed[..trimmed.len() - suffix.len()].trim();
        if base.is_empty() {
            continue;
        }
        if let Some(id) = data.find_station(base) {
            return Some(id);
        }
    }
    None
}

/// 终点站集合：默认只有指定站；开启目的地同城展开时并入同城站。
///
/// 同城站只作为“到达即算到达”的终点候选，不生成入城接驳段。
pub(crate) fn destination_stations(
    data: &Timetable,
    to: usize,
    include_same_city: bool,
) -> Vec<usize> {
    let mut stations = vec![to];
    if !include_same_city {
        return stations;
    }
    let Some(station) = data.stations.get(to) else {
        return stations;
    };
    for link in &station.links {
        if link.to != to && !stations.contains(&link.to) {
            stations.push(link.to);
        }
    }
    stations
}

/// 普通标签搜索：从起点逐轮展开，最多 `max_transfers` 次换乘。
///
/// 已覆盖同城接驳、屏蔽车次 / 服务日、卧铺排除、必经站、限定换乘站
/// 与窗口模式的首段日界；语义以 TypeScript `Planner.expandFrontier` 为准。
pub fn search(data: &Timetable, from: usize, to: usize, opt: &SearchOptions) -> Vec<Journey> {
    search_set_with_stats(data, &[from], &[to], opt).journeys
}

/// 普通标签搜索，同时返回与 TypeScript `Planner` 一致的候选统计。
pub fn search_with_stats(
    data: &Timetable,
    from: usize,
    to: usize,
    opt: &SearchOptions,
) -> SearchResult {
    search_set_with_stats(data, &[from], &[to], opt)
}

/// 候选集合搜索：起点、终点各取候选站并集，统一去重后按同一排序截断。
///
/// 起点候选已是明确的车站集合，不再额外展开出发端同城站；终点候选仍需
/// 遵守 `include_same_city_at_destination`。单站调用保持原语义不变。
pub fn search_set(
    data: &Timetable,
    from: &[usize],
    to: &[usize],
    opt: &SearchOptions,
) -> Vec<Journey> {
    search_set_with_stats(data, from, to, opt).journeys
}

/// 候选集合搜索，同时返回候选统计。
pub fn search_set_with_stats(
    data: &Timetable,
    from: &[usize],
    to: &[usize],
    opt: &SearchOptions,
) -> SearchResult {
    search_set_with_report(data, from, to, opt, SearchSetExecution::Parallel).result
}

/// 候选集合搜索，并返回每个起点的耗时。
///
/// `Parallel` 与生产路径一致；`Serial` 按起点顺序逐个执行，用于确认并行
/// 加速比和定位负载不均衡。两者共用同一套去重、排序和截断逻辑。
pub fn search_set_with_report(
    data: &Timetable,
    from: &[usize],
    to: &[usize],
    opt: &SearchOptions,
    execution: SearchSetExecution,
) -> SearchSetReport {
    let mut origins: Vec<usize> = from
        .iter()
        .copied()
        .filter(|&station| station < data.stations.len())
        .collect();
    origins.sort_unstable();
    origins.dedup();
    let mut destinations: Vec<usize> = to
        .iter()
        .copied()
        .filter(|&station| station < data.stations.len())
        .collect();
    destinations.sort_unstable();
    destinations.dedup();
    if origins.is_empty() || destinations.is_empty() {
        return SearchSetReport {
            result: SearchResult {
                journeys: Vec::new(),
                stats: "候选 0 条".to_string(),
            },
            origins: Vec::new(),
        };
    }
    let index = (origins.len() > 1).then(|| StationIndex::build(data));
    let mut set_opt = opt.clone();
    if origins.len() > 1 {
        set_opt.include_same_city_at_start = false;
    }
    let mut journeys = Vec::new();
    let mut stats_total = 0usize;
    let mut timings = Vec::new();
    for run in search_origins(
        data,
        index.as_ref(),
        &origins,
        &destinations,
        &set_opt,
        execution,
    ) {
        stats_total += run.candidates;
        journeys.extend(run.result.journeys);
        timings.push(OriginSearchTiming {
            origin: run.origin,
            elapsed: run.elapsed,
            expand: run.expand,
            assemble: run.assemble,
            candidates: run.candidates,
            journeys: run.journeys,
        });
    }
    if origins.len() == 1 {
        return SearchSetReport {
            result: SearchResult {
                journeys,
                stats: format!("候选 {stats_total} 条"),
            },
            origins: timings,
        };
    }
    let mut seen = HashSet::new();
    journeys.retain(|journey| seen.insert(journey.signature()));
    journeys.sort_by(|a, b| {
        a.duration()
            .cmp(&b.duration())
            .then_with(|| a.transfer_count().cmp(&b.transfer_count()))
            .then_with(|| b.first_dep.cmp(&a.first_dep))
    });
    journeys.truncate(opt.top_k);
    SearchSetReport {
        result: SearchResult {
            journeys,
            stats: format!("候选 {stats_total} 条"),
        },
        origins: timings,
    }
}

/// 单次候选集合查询可用的起点搜索线程数。
///
/// 使用标准库读取操作系统允许的并行度（包含超线程，并遵守 cgroup 配额），
/// 不写死线程数；实际线程数还会被起点数量限制。
pub fn search_max_workers() -> usize {
    std::thread::available_parallelism()
        .map(|value| value.get())
        .unwrap_or(1)
}

struct OriginRun {
    origin: usize,
    elapsed: Duration,
    expand: Duration,
    assemble: Duration,
    candidates: usize,
    journeys: usize,
    result: SearchResult,
}

struct SearchOutcome {
    result: SearchResult,
    expand: Duration,
    assemble: Duration,
}

fn search_origin(
    data: &Timetable,
    index: Option<&StationIndex>,
    origin: usize,
    destinations: &[usize],
    opt: &SearchOptions,
) -> SearchOutcome {
    let origin_destinations: Vec<usize> = destinations
        .iter()
        .copied()
        .filter(|&station| station != origin)
        .collect();
    if origin_destinations.is_empty() {
        return SearchOutcome {
            result: SearchResult {
                journeys: Vec::new(),
                stats: "候选 0 条".to_string(),
            },
            expand: Duration::ZERO,
            assemble: Duration::ZERO,
        };
    }
    search_internal(data, index, origin, &origin_destinations, opt)
}

fn candidate_count(result: &SearchResult) -> usize {
    result
        .stats
        .strip_prefix("候选 ")
        .and_then(|rest| rest.strip_suffix(" 条"))
        .and_then(|count| count.parse::<usize>().ok())
        .unwrap_or(0)
}

fn timed_origin(
    data: &Timetable,
    index: Option<&StationIndex>,
    origin: usize,
    destinations: &[usize],
    opt: &SearchOptions,
) -> OriginRun {
    let started = Instant::now();
    let outcome = search_origin(data, index, origin, destinations, opt);
    let result = outcome.result;
    let candidates = candidate_count(&result);
    let journeys = result.journeys.len();
    OriginRun {
        origin,
        elapsed: started.elapsed(),
        expand: outcome.expand,
        assemble: outcome.assemble,
        candidates,
        journeys,
        result,
    }
}

fn search_origins(
    data: &Timetable,
    index: Option<&StationIndex>,
    origins: &[usize],
    destinations: &[usize],
    opt: &SearchOptions,
    execution: SearchSetExecution,
) -> Vec<OriginRun> {
    if execution == SearchSetExecution::Serial || origins.len() <= 1 {
        return origins
            .iter()
            .map(|&origin| timed_origin(data, index, origin, destinations, opt))
            .collect();
    }
    let workers = search_max_workers().min(origins.len());
    if workers <= 1 {
        return origins
            .iter()
            .map(|&origin| timed_origin(data, index, origin, destinations, opt))
            .collect();
    }
    let next_slot = AtomicUsize::new(0);
    let mut indexed: Vec<(usize, OriginRun)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                let next_slot = &next_slot;
                scope.spawn(move || {
                    let mut results = Vec::new();
                    loop {
                        let slot = next_slot.fetch_add(1, Ordering::Relaxed);
                        if slot >= origins.len() {
                            break;
                        }
                        results.push((
                            slot,
                            timed_origin(data, index, origins[slot], destinations, opt),
                        ));
                    }
                    results
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| match handle.join() {
                Ok(results) => results,
                Err(_) => panic!("起点搜索线程异常退出"),
            })
            .collect()
    });
    indexed.sort_unstable_by_key(|(index, _)| *index);
    indexed.into_iter().map(|(_, result)| result).collect()
}

fn search_internal(
    data: &Timetable,
    index: Option<&StationIndex>,
    from: usize,
    to: &[usize],
    opt: &SearchOptions,
) -> SearchOutcome {
    if from >= data.stations.len() || to.iter().any(|&station| station >= data.stations.len()) {
        return SearchOutcome {
            result: SearchResult {
                journeys: Vec::new(),
                stats: "候选 0 条".to_string(),
            },
            expand: Duration::ZERO,
            assemble: Duration::ZERO,
        };
    }
    let expand_started = Instant::now();
    let max_rounds = opt.max_transfers.min(3) + 1;
    let mut terminal_targets = vec![false; data.stations.len()];
    for &station in to {
        for candidate in destination_stations(data, station, opt.include_same_city_at_destination) {
            if let Some(target) = terminal_targets.get_mut(candidate) {
                *target = true;
            }
        }
    }
    let ctx = SearchContext::new(opt, &terminal_targets, index);
    let mut store = LabelStore::default();
    let mut rounds: Vec<Vec<Vec<engine::LabelId>>> = (0..=max_rounds)
        .map(|_| vec![Vec::new(); data.stations.len()])
        .collect();
    let mut terminal_rounds: Vec<Vec<Vec<engine::LabelId>>> = (0..=max_rounds)
        .map(|_| vec![Vec::new(); data.stations.len()])
        .collect();
    let start = if opt.start_minutes >= 0 {
        opt.start_minutes
    } else {
        opt.depart_earliest
    };
    let root = store.push_root(start, opt);
    add_label(
        &store,
        &mut rounds[0],
        &mut terminal_rounds[0],
        from,
        root,
        ctx,
    );
    if opt.include_same_city_at_start {
        expand_city(
            data,
            &mut store,
            &mut rounds[0],
            &mut terminal_rounds[0],
            from,
            ctx,
        );
    }

    for round in 1..=max_rounds {
        let (previous, current) = rounds.split_at_mut(round);
        let (_, current_terminal) = terminal_rounds.split_at_mut(round);
        expand_round(
            data,
            &mut store,
            &previous[round - 1],
            &mut current[0],
            &mut current_terminal[0],
            from,
            ctx,
        );
        if opt.allow_same_city_transfer {
            expand_city(
                data,
                &mut store,
                &mut current[0],
                &mut current_terminal[0],
                from,
                ctx,
            );
        }
    }
    let expand = expand_started.elapsed();
    let assemble_started = Instant::now();
    let result = assemble(data, &store, &terminal_rounds, to, opt);
    SearchOutcome {
        result,
        expand,
        assemble: assemble_started.elapsed(),
    }
}

/// 直达查询：只展开一趟车，不涉及换乘、同城接驳或数据补全。
///
/// 语义与 TypeScript 规划器的第一轮标签一致：
/// 跳过停运车、按车型过滤、取最早可上车的停站、统一套用出发/到达窗口，
/// 最后按 _时长 → 换乘次数 → 出发时间倒序_ 排序并截断。
///
pub fn direct_search(
    data: &Timetable,
    from: usize,
    to: usize,
    opt: &SearchOptions,
) -> Vec<Journey> {
    let mut direct = opt.clone();
    direct.max_transfers = 0;
    search(data, from, to, &direct)
}
