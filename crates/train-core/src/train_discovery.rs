//! 按查询补全：用车站大屏找快照里完全没有的车次，再逐趟拉停站写覆盖。
//!
//! 只查用户问的两个站和当天，不发全量同步。车站大屏结果由外壳做短时缓存；
//! 每趟停站仍由 `sync_train_stops` 校验顺序、diff 与落库。

use std::collections::{HashMap, HashSet};

use crate::dated_snapshots::is_iso_date;
use crate::snapshot_identity::station_key_of;
use crate::station_departure::{parse_station_departures, parse_train_terminals};
use crate::train_sync::{
    TrainStopStore, TrainStopSyncAction, TrainStopSyncOptions, TrainStopSyncResult,
    sync_train_stops,
};
use crate::types::Journey;

pub const DISCOVERY_CACHE_NAMESPACE: &str = "station-board";
pub const DEFAULT_DISCOVERY_TTL_MS: u64 = 10 * 60 * 1000;
pub const DEFAULT_DISCOVERY_BUDGET: usize = 4;
pub const DISCOVERY_AUDIT_SOURCE: &str = "12306-station-board";
pub const DEFAULT_TRANSFER_MAX_HUBS: usize = 2;
pub const DEFAULT_TRANSFER_MAX_JOURNEYS: usize = 8;

/// 车站大屏缓存中的候选车次；旧缓存可能没有始发 / 终到站。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiscoverCandidate {
    pub code: String,
    pub train_no: String,
    pub from: String,
    pub to: String,
}

/// 车站大屏发现的一趟车。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiscoveredTrain {
    pub code: String,
    pub train_no: String,
    pub from: String,
    pub to: String,
}

/// 一轮车站大屏请求的结果；`by_station_name` 以输入站名原始值为键。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StationBoardResult {
    pub trains: Vec<DiscoveredTrain>,
    pub queried: usize,
    pub by_station_name: HashMap<String, HashSet<String>>,
}

/// 单趟同步被跳过时的车次与中文原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoverySkip {
    pub train_code: String,
    pub reason: String,
}

/// 一次按站对补全的可观测结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoverWindowResult {
    pub service_date: String,
    pub from: String,
    pub to: String,
    pub reason: String,
    pub cached: bool,
    pub queried: usize,
    pub candidates: usize,
    pub missing: usize,
    pub remaining: usize,
    pub attempted: usize,
    pub created: usize,
    pub updated: usize,
    pub unchanged: usize,
    pub failed: usize,
    pub budget_skipped: usize,
    pub request_failed: bool,
    pub skipped: Vec<DiscoverySkip>,
}

/// 写入发现观测的聚合增量；由外壳累加到 SQLite。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveryAuditDelta {
    pub service_date: String,
    pub from_station: String,
    pub to_station: String,
    pub source: String,
    pub cached: bool,
    pub queried: usize,
    pub candidates: usize,
    pub missing: usize,
    pub attempted: usize,
    pub created: usize,
    pub updated: usize,
    pub unchanged: usize,
    pub skipped: usize,
    pub skip_no_train_no: usize,
    pub skip_not_in_sequence: usize,
    pub skip_sparse_stops: usize,
    pub skip_other: usize,
    pub failed: usize,
    pub request_failed: bool,
    pub budget_skipped: usize,
    pub remaining: usize,
    pub at: String,
}

/// 换乘段重查的效果增量，留给自动搜索接线时使用。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveryPlanEffectDelta {
    pub service_date: String,
    pub from_station: String,
    pub to_station: String,
    pub plans_before: usize,
    pub plans_after: usize,
    pub at: String,
}

/// 发现观测落点；写失败不影响补全。
pub trait DiscoveryStatsSink {
    fn record(&mut self, delta: &DiscoveryAuditDelta) -> Result<(), String>;
}

/// 车站大屏候选缓存；键与值语义对齐 TypeScript `JsonCacheStore`。
pub trait DiscoveryCache {
    fn get(&mut self, namespace: &str, key: &str) -> Option<Vec<DiscoverCandidate>>;
    fn set(&mut self, namespace: &str, key: &str, candidates: Vec<DiscoverCandidate>, ttl_ms: u64);
}

type StationBoardFn<'a> = dyn FnMut(&str, &[String]) -> Result<StationBoardResult, String> + 'a;
type FetchStopsFn<'a> = dyn FnMut(&str, &str) -> Result<Vec<String>, String> + 'a;
type DiscoverWindowFn<'a> =
    dyn FnMut(&str, &str, &str, usize) -> Result<DiscoverWindowResult, String> + 'a;

/// 发现统计的稳定跳过桶。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscoverySkipReason {
    NoTrainNo,
    NotInSequence,
    SparseStops,
    Other,
}

/// 把单趟同步的中文原因收敛成稳定统计桶；新原因先落入 other。
pub fn classify_discovery_skip_reason(reason: &str) -> DiscoverySkipReason {
    if reason.contains("train_no") {
        DiscoverySkipReason::NoTrainNo
    } else if reason.contains("不经过") {
        DiscoverySkipReason::NotInSequence
    } else if reason.contains("明显少于本地") {
        DiscoverySkipReason::SparseStops
    } else {
        DiscoverySkipReason::Other
    }
}

pub struct DiscoverWindowOptions<'a> {
    pub service_date: &'a str,
    pub from: &'a str,
    pub to: &'a str,
    pub budget: Option<usize>,
    pub ttl_ms: Option<u64>,
    pub now_ms: i64,
    pub source: Option<&'a str>,
    pub source_priority: i64,
    pub log: Option<&'a dyn Fn(&str)>,
}

fn empty_result(options: &DiscoverWindowOptions<'_>, reason: &str) -> DiscoverWindowResult {
    empty_discovery_result(options.service_date, options.from, options.to, reason)
}

/// 构造一条没有实际补全动作的结果。
pub fn empty_discovery_result(
    service_date: &str,
    from: &str,
    to: &str,
    reason: &str,
) -> DiscoverWindowResult {
    DiscoverWindowResult {
        service_date: service_date.to_string(),
        from: from.to_string(),
        to: to.to_string(),
        reason: reason.to_string(),
        cached: false,
        queried: 0,
        candidates: 0,
        missing: 0,
        remaining: 0,
        attempted: 0,
        created: 0,
        updated: 0,
        unchanged: 0,
        failed: 0,
        budget_skipped: 0,
        request_failed: false,
        skipped: Vec::new(),
    }
}

/// 本地快照对一个站对的覆盖；用于判断候选车次是否已经能查到。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiscoveryCoverage {
    stops: HashMap<String, HashMap<String, usize>>,
    terminals: HashMap<String, String>,
    from_key: String,
    to_key: String,
}

impl DiscoveryCoverage {
    /// 从整日快照正文解析站序与终到站；解析失败按“不完整”处理。
    pub fn from_snapshot(service_date: &str, snapshot: &str, from: &str, to: &str) -> Self {
        let mut stops: HashMap<String, HashMap<String, usize>> = HashMap::new();
        for row in parse_station_departures(service_date, snapshot, &HashMap::new()) {
            let train = stops.entry(row.train_code).or_default();
            let name = station_key_of(&row.station_name);
            let seen = train.get(&name).copied();
            if seen.is_none_or(|seen| row.stop_seq < seen) {
                train.insert(name, row.stop_seq);
            }
        }
        Self {
            stops,
            terminals: parse_train_terminals(snapshot),
            from_key: station_key_of(from),
            to_key: station_key_of(to),
        }
    }

    /// 本地快照是否已经覆盖 `from → to`，或该车终到查询终点。
    pub fn is_locally_complete(&self, train_code: &str) -> bool {
        let Some(stops) = self.stops.get(train_code) else {
            return false;
        };
        let Some(from_seq) = stops.get(&self.from_key).copied() else {
            return false;
        };
        match stops.get(&self.to_key).copied() {
            Some(to_seq) => from_seq < to_seq,
            None => {
                station_key_of(
                    self.terminals
                        .get(train_code)
                        .map(String::as_str)
                        .unwrap_or(""),
                ) == self.to_key
            }
        }
    }
}

/// 车站大屏候选的纯规划结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiscoveryCandidatePlan {
    pub candidates: Vec<DiscoverCandidate>,
    pub fallback_tried: bool,
}

/// 过滤缓存里与查询方向相反的车次；缓存版本升级后可整体替换。
pub fn filter_cached_candidates(
    candidates: Vec<DiscoverCandidate>,
    from: &str,
    to: &str,
) -> Vec<DiscoverCandidate> {
    let from_key = station_key_of(from);
    let to_key = station_key_of(to);
    candidates
        .into_iter()
        .filter(|entry| !is_reverse_candidate(entry, &from_key, &to_key))
        .collect()
}

/// 把车站大屏结果收敛成候选列表：先取两端交集，必要时用出发站大屏兜底。
pub fn plan_board_candidates(
    found: &StationBoardResult,
    from: &str,
    to: &str,
    coverage: &DiscoveryCoverage,
) -> DiscoveryCandidatePlan {
    let from_key = station_key_of(from);
    let to_key = station_key_of(to);
    let from_codes = found.by_station_name.get(from).cloned().unwrap_or_default();
    let to_codes = found.by_station_name.get(to).cloned().unwrap_or_default();
    let train_by_code: HashMap<&str, &DiscoveredTrain> = found
        .trains
        .iter()
        .map(|train| (train.code.as_str(), train))
        .collect();
    let rank_by_terminal = |codes: &HashSet<String>| -> Vec<DiscoverCandidate> {
        let mut ranked: Vec<(u8, DiscoverCandidate)> = codes
            .iter()
            .filter_map(|code| {
                let train = train_by_code.get(code.as_str())?;
                if station_key_of(&train.to) != to_key {
                    return None;
                }
                let rank = if station_key_of(&train.from) == from_key {
                    0
                } else {
                    1
                };
                Some((
                    rank,
                    DiscoverCandidate {
                        code: code.clone(),
                        train_no: train.train_no.clone(),
                        from: train.from.clone(),
                        to: train.to.clone(),
                    },
                ))
            })
            .collect();
        ranked.sort_by(|left, right| {
            left.0
                .cmp(&right.0)
                .then_with(|| left.1.code.cmp(&right.1.code))
        });
        ranked.into_iter().map(|(_, candidate)| candidate).collect()
    };

    let mut intersection: Vec<DiscoverCandidate> = Vec::new();
    for code in &from_codes {
        if !to_codes.contains(code) {
            continue;
        }
        let train = train_by_code.get(code.as_str());
        // 大屏同时包含到达车：始发站是查询终点、或终到站是查询起点的车
        // 都是反方向，别浪费停站预算。
        let candidate = DiscoverCandidate {
            code: code.clone(),
            train_no: train
                .map(|train| train.train_no.clone())
                .unwrap_or_default(),
            from: train.map(|train| train.from.clone()).unwrap_or_default(),
            to: train.map(|train| train.to.clone()).unwrap_or_default(),
        };
        if is_reverse_candidate(&candidate, &from_key, &to_key) {
            continue;
        }
        intersection.push(candidate);
    }
    // 终到站就是查询终点的车更像直达车，优先用预算。
    intersection.sort_by(|left, right| {
        let left_rank = if station_key_of(&left.to) == to_key {
            0
        } else {
            1
        };
        let right_rank = if station_key_of(&right.to) == to_key {
            0
        } else {
            1
        };
        left_rank
            .cmp(&right_rank)
            .then_with(|| left.code.cmp(&right.code))
    });
    let mut fallback_tried = false;
    let mut candidates = intersection;
    if !candidates
        .iter()
        .any(|entry| !coverage.is_locally_complete(&entry.code))
    {
        // 交集为空、或交集车次本地都已覆盖，不代表没有直达车：车站大屏
        // 可能在某一端漏了车次。用出发站大屏兜底，只认终到站匹配的车次。
        fallback_tried = true;
        candidates = rank_by_terminal(&from_codes);
    }
    DiscoveryCandidatePlan {
        candidates,
        fallback_tried,
    }
}

/// 缺失车次与预算截断的纯规划结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiscoveryBudgetPlan {
    pub candidates: usize,
    pub missing: usize,
    pub remaining: usize,
    pub budget_skipped: usize,
    pub selected: Vec<DiscoverCandidate>,
}

/// 按本地覆盖过滤缺失车次，并按预算截断；顺序保持不变。
pub fn plan_discovery_budget(
    candidates: &[DiscoverCandidate],
    coverage: &DiscoveryCoverage,
    budget: usize,
) -> DiscoveryBudgetPlan {
    let missing: Vec<&DiscoverCandidate> = candidates
        .iter()
        .filter(|entry| !coverage.is_locally_complete(&entry.code))
        .collect();
    let selected: Vec<DiscoverCandidate> = missing
        .iter()
        .take(budget)
        .map(|entry| (*entry).clone())
        .collect();
    DiscoveryBudgetPlan {
        candidates: candidates.len(),
        missing: missing.len(),
        remaining: missing.len() - selected.len(),
        budget_skipped: missing.len() - selected.len(),
        selected,
    }
}

/// 没有选中任何车次时的用户提示。
pub fn discovery_selection_reason(
    queried: usize,
    plan: &DiscoveryBudgetPlan,
    fallback_tried: bool,
) -> String {
    if plan.missing > 0 {
        "超出本次补全预算".to_string()
    } else if queried == 0 && plan.candidates == 0 {
        "缺少站名电报码；先运行 snapshots sync 或更新离线包".to_string()
    } else if fallback_tried {
        "站对交集为空；出发站大屏也没有未入库的终到匹配车次".to_string()
    } else {
        "没有发现缺失车次".to_string()
    }
}

/// 单趟同步结果的计数聚合。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiscoverySyncTally {
    pub created: usize,
    pub updated: usize,
    pub unchanged: usize,
    pub failed: usize,
    pub skipped: Vec<DiscoverySkip>,
}

impl DiscoverySyncTally {
    pub fn record(&mut self, train_code: &str, synced: &TrainStopSyncResult) {
        match synced.action {
            TrainStopSyncAction::Created => self.created += 1,
            TrainStopSyncAction::Updated => self.updated += 1,
            TrainStopSyncAction::Unchanged => self.unchanged += 1,
            TrainStopSyncAction::Failed => self.failed += 1,
            TrainStopSyncAction::Skipped => self.skipped.push(DiscoverySkip {
                train_code: train_code.to_string(),
                reason: synced.reason.clone(),
            }),
        }
    }
}

fn iso_at_ms(now_ms: i64) -> Result<String, String> {
    let timestamp = jiff::Timestamp::from_millisecond(now_ms)
        .map_err(|error| format!("时间戳超出可表示范围：{error}"))?;
    Ok(format!("{timestamp:.3}"))
}

fn finish(
    options: &DiscoverWindowOptions<'_>,
    result: DiscoverWindowResult,
    stats: Option<&mut dyn DiscoveryStatsSink>,
) -> DiscoverWindowResult {
    let Some(stats) = stats else {
        return result;
    };
    let delta = match discovery_audit_delta(options, &result) {
        Ok(delta) => delta,
        Err(error) => {
            if let Some(log) = options.log {
                log(&format!("发现统计写入失败（不影响补全）：{error}"));
            }
            return result;
        }
    };
    if let Err(error) = stats.record(&delta)
        && let Some(log) = options.log
    {
        log(&format!("发现统计写入失败（不影响补全）：{error}"));
    }
    result
}

/// 把一次补全结果聚合成观测增量；时间戳非法时返回错误。
pub fn discovery_audit_delta(
    options: &DiscoverWindowOptions<'_>,
    result: &DiscoverWindowResult,
) -> Result<DiscoveryAuditDelta, String> {
    let mut skip_no_train_no = 0usize;
    let mut skip_not_in_sequence = 0usize;
    let mut skip_sparse_stops = 0usize;
    let mut skip_other = 0usize;
    for skip in &result.skipped {
        match classify_discovery_skip_reason(&skip.reason) {
            DiscoverySkipReason::NoTrainNo => skip_no_train_no += 1,
            DiscoverySkipReason::NotInSequence => skip_not_in_sequence += 1,
            DiscoverySkipReason::SparseStops => skip_sparse_stops += 1,
            DiscoverySkipReason::Other => skip_other += 1,
        }
    }
    let at = iso_at_ms(options.now_ms)?;
    Ok(DiscoveryAuditDelta {
        service_date: result.service_date.clone(),
        from_station: result.from.clone(),
        to_station: result.to.clone(),
        source: options
            .source
            .filter(|source| !source.is_empty())
            .unwrap_or(DISCOVERY_AUDIT_SOURCE)
            .to_string(),
        cached: result.cached,
        queried: result.queried,
        candidates: result.candidates,
        missing: result.missing,
        attempted: result.attempted,
        created: result.created,
        updated: result.updated,
        unchanged: result.unchanged,
        skipped: result.skipped.len(),
        skip_no_train_no,
        skip_not_in_sequence,
        skip_sparse_stops,
        skip_other,
        failed: result.failed,
        request_failed: result.request_failed,
        budget_skipped: result.budget_skipped,
        remaining: result.remaining,
        at,
    })
}

fn is_reverse_candidate(candidate: &DiscoverCandidate, from_key: &str, to_key: &str) -> bool {
    station_key_of(&candidate.from) == to_key || station_key_of(&candidate.to) == from_key
}

/// 按站对发现并补全缺失车次。
///
/// 网络、缓存与统计都由调用方注入；核心只负责候选过滤、预算和逐趟同步。
#[allow(clippy::too_many_arguments)]
pub fn discover_window_trains<S>(
    options: &DiscoverWindowOptions<'_>,
    store: &mut S,
    mut cache: Option<&mut dyn DiscoveryCache>,
    discover: &mut StationBoardFn<'_>,
    fetch_stops: &mut FetchStopsFn<'_>,
    stats: Option<&mut dyn DiscoveryStatsSink>,
) -> Result<DiscoverWindowResult, String>
where
    S: TrainStopStore,
{
    let service_date = options.service_date;
    if !is_iso_date(service_date) {
        return Err(format!("服务日不合法：{service_date}"));
    }
    if options.from.is_empty() || options.to.is_empty() || options.from == options.to {
        return Ok(empty_result(options, "查询站对不合法"));
    }
    if !store.has_snapshot(service_date) {
        return Ok(empty_result(options, "该服务日没有快照"));
    }
    let Some(snapshot) = store.snapshot_text(service_date)? else {
        return Ok(empty_result(options, "该服务日没有快照"));
    };

    let coverage =
        DiscoveryCoverage::from_snapshot(service_date, &snapshot, options.from, options.to);

    let ttl_ms = options.ttl_ms.unwrap_or(DEFAULT_DISCOVERY_TTL_MS);
    // v5 起同时过滤“终到查询起点”的反方向车，旧键直接失效。
    let cache_key = format!("{service_date}|{}|{}|v5", options.from, options.to);
    let mut cached = false;
    let mut queried = 0usize;
    let mut fallback_tried = false;
    let candidates = if let Some(hit) = cache
        .as_deref_mut()
        .and_then(|cache| cache.get(DISCOVERY_CACHE_NAMESPACE, &cache_key))
    {
        cached = true;
        filter_cached_candidates(hit, options.from, options.to)
    } else {
        let found = match discover(
            service_date,
            &[options.from.to_string(), options.to.to_string()],
        ) {
            Ok(found) => found,
            Err(error) => {
                let mut result = empty_result(options, &format!("车站大屏请求失败：{error}"));
                result.request_failed = true;
                return Ok(finish(options, result, stats));
            }
        };
        queried = found.queried;
        let plan = plan_board_candidates(&found, options.from, options.to, &coverage);
        fallback_tried = plan.fallback_tried;
        let result = plan.candidates;
        if let Some(cache) = cache {
            cache.set(
                DISCOVERY_CACHE_NAMESPACE,
                &cache_key,
                result.clone(),
                ttl_ms,
            );
        }
        result
    };

    let budget = options.budget.unwrap_or(DEFAULT_DISCOVERY_BUDGET);
    let plan = plan_discovery_budget(&candidates, &coverage, budget);
    let mut result = DiscoverWindowResult {
        service_date: service_date.to_string(),
        from: options.from.to_string(),
        to: options.to.to_string(),
        reason: String::new(),
        cached,
        queried,
        candidates: plan.candidates,
        missing: plan.missing,
        remaining: plan.remaining,
        attempted: plan.selected.len(),
        created: 0,
        updated: 0,
        unchanged: 0,
        failed: 0,
        budget_skipped: plan.budget_skipped,
        request_failed: false,
        skipped: Vec::new(),
    };
    if plan.selected.is_empty() {
        result.reason = discovery_selection_reason(queried, &plan, fallback_tried);
        return Ok(finish(options, result, stats));
    }

    let mut tally = DiscoverySyncTally::default();
    for entry in &plan.selected {
        if entry.train_no.is_empty() {
            tally.skipped.push(DiscoverySkip {
                train_code: entry.code.clone(),
                reason: "车站大屏没有返回 train_no".to_string(),
            });
            continue;
        }
        let sync_options = TrainStopSyncOptions {
            service_date,
            train_code: &entry.code,
            train_no: Some(&entry.train_no),
            source: options.source.unwrap_or(DISCOVERY_AUDIT_SOURCE),
            source_priority: options.source_priority,
            now_ms: options.now_ms,
            require_sequence: Some((options.from, options.to)),
            defer_index: true,
        };
        let synced = sync_train_stops(&sync_options, &mut *store, |train_no, date| {
            fetch_stops(train_no, date)
        })?;
        tally.record(&entry.code, &synced);
    }
    result.created = tally.created;
    result.updated = tally.updated;
    result.unchanged = tally.unchanged;
    result.failed = tally.failed;
    result.skipped = tally.skipped;
    if result.created + result.updated > 0 {
        store.rebuild_station_index(service_date)?;
    }
    Ok(finish(options, result, stats))
}

/// 从搜索结果里提取换乘站，作为下一轮按站补全的目标。
///
/// 每趟行程只取最后一段的出发站：这是真正决定“能不能到终点”的换乘点，
/// 多段行程的中间换乘不逐个试。按出现顺序取前 `limit` 个，同名只算一次。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferTarget {
    pub service_date: String,
    pub hub: String,
}

pub fn collect_transfer_targets(
    journeys: &[Journey],
    station_name: &dyn Fn(usize) -> String,
    limit: usize,
) -> Vec<TransferTarget> {
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for journey in journeys {
        if journey.legs.len() < 2 {
            continue;
        }
        let last = journey.legs.last().expect("legs 至少两段");
        let name = station_name(last.from_station);
        if name.is_empty() || !is_iso_date(&last.service_date) {
            continue;
        }
        if !seen.insert(name.clone()) {
            continue;
        }
        result.push(TransferTarget {
            service_date: last.service_date.clone(),
            hub: name,
        });
        if result.len() >= limit {
            break;
        }
    }
    result
}

pub struct DiscoverTransferOptions<'a> {
    /// 最终目的地。
    pub to: &'a str,
    pub journeys: &'a [Journey],
    pub station_name: &'a dyn Fn(usize) -> String,
    pub max_hubs: Option<usize>,
    /// 每个换乘站最多补几趟；负值按 0 处理。
    pub per_hub_budget: Option<i64>,
    /// 不参与补全的站名，通常传查询起点。
    pub exclude: &'a [String],
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiscoverTransferResult {
    pub changed: bool,
    pub remaining: usize,
    pub results: Vec<DiscoverWindowResult>,
}

/// 按搜索结果里的换乘站补全“换乘站→终点”的缺失车次。
///
/// 每个换乘站单独受预算限制；补全动作由调用方注入，避免核心依赖完整流程。
pub fn discover_transfer_segments(
    options: &DiscoverTransferOptions<'_>,
    discover_window: &mut DiscoverWindowFn<'_>,
) -> Result<DiscoverTransferResult, String> {
    let targets = collect_transfer_targets(
        options.journeys,
        options.station_name,
        options.max_hubs.unwrap_or(DEFAULT_TRANSFER_MAX_HUBS),
    );
    let budget = options.per_hub_budget.unwrap_or(2).max(0) as usize;
    let mut result = DiscoverTransferResult::default();
    if budget == 0 {
        return Ok(result);
    }
    let exclude: HashSet<&str> = options.exclude.iter().map(String::as_str).collect();
    for target in targets {
        if target.hub.is_empty()
            || target.hub == options.to
            || exclude.contains(target.hub.as_str())
        {
            continue;
        }
        let outcome = discover_window(&target.service_date, &target.hub, options.to, budget)?;
        result.changed |= outcome.created + outcome.updated > 0;
        result.remaining += outcome.remaining;
        result.results.push(outcome);
    }
    Ok(result)
}

/// 还有未补全车次时的提示；没有缺口返回空串，CLI 与 Web 共用。
pub fn discovery_notice(remaining: i64) -> String {
    let count = remaining.max(0);
    if count == 0 {
        return String::new();
    }
    format!("还有 {count} 趟车次未补全，再查一次可继续补全（每次受预算限制）。")
}

#[cfg(test)]
mod tests;
