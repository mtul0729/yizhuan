//! 产品级搜索门面：站名解析、三种模式编排、统一出口约束与结果文本。
//!
//! 移植自 TypeScript `packages/core/src/searchEngine.ts` 的 `SearchEngine.search`。
//! 核心不加载窗口快照、不访问网络；调用方注入已选好的时刻表，并通过
//! [`StoppedVerifier`] 提供在线停运核验能力。

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Serialize;

use crate::dated_snapshots::{add_days_iso, days_between_iso};
use crate::hub_recommend::{HubRecommendOptions, HubRecommendation, HubRecommender};
use crate::journey_filter::{
    has_arrival_limit, pass_arrival, pass_departure, pass_journey_constraints,
};
use crate::journey_view::{JourneyView, JourneyViewOptions, build_journey_view};
use crate::multi_transfer::MultiTransferSearch;
use crate::search::{SearchOptions, resolve_station};
use crate::search_modes::{
    PerfProfile, TightTransfers, build_multi_options, build_split_options, format_mode_result,
    format_result,
};
use crate::seat_rules::SeatRules;
use crate::segment_split::SegmentSplitSearch;
use crate::service_calendar::{base_code, schedule_key};
use crate::types::{Journey, Timetable};

/// 单次搜索累计剔除的停运车次上限；超过后停止继续联网核验，避免结果集异常时失控。
pub const MAX_STOPPED_SCHEDULES: usize = 120;

/// 搜索模式；默认与产品普通搜索一致。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SearchMode {
    #[default]
    Normal,
    Multi,
    Split,
}

impl SearchMode {
    pub fn as_str(self) -> &'static str {
        match self {
            SearchMode::Normal => "normal",
            SearchMode::Multi => "multi",
            SearchMode::Split => "split",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            SearchMode::Normal => "普通（最快）",
            SearchMode::Multi => "多换乘（换乘次数优先，可绕远）",
            SearchMode::Split => "拆段替换（先算最快，再把高铁段拆成多段）",
        }
    }
}

/// 外壳注入的查询环境；窗口加载、网络能力与乘车日都由调用方决定。
#[derive(Debug, Clone)]
pub struct SearchExtras {
    pub mode: SearchMode,
    /// 紧凑换乘“可少等”分钟数。
    pub slack: i32,
    /// 乘车日，`YYYY-MM-DD`；为空表示未指定日期。
    pub travel_date: String,
    /// 外壳当前是否具备联网能力。
    pub can_network: bool,
    /// 是否允许联网核验；显式 false 时只查离线数据。
    pub verify_online: bool,
}

impl Default for SearchExtras {
    fn default() -> Self {
        Self {
            mode: SearchMode::Normal,
            slack: 0,
            travel_date: String::new(),
            can_network: false,
            verify_online: true,
        }
    }
}

impl SearchExtras {
    /// 与 TypeScript 一致的联网核验条件：有日期、有网络且未显式关闭。
    pub fn network_enabled(&self) -> bool {
        !self.travel_date.is_empty() && self.can_network && self.verify_online
    }
}

/// 在线停运核验端口；外壳用 12306 开行日历实现，核心只消费结果。
pub trait StoppedVerifier {
    /// 返回给定服务日明确停运的 base code。
    fn find_stopped(&mut self, codes: &[String], service_date: &str) -> HashSet<String>;

    /// 对离线标记停运的车次返回未确认运行（非 Running）的 base code。
    fn find_not_running(&mut self, codes: &[String], service_date: &str) -> HashSet<String>;

    /// 自上次调用以来真正发起 12306 核验的车次数；缓存命中返回 0。
    fn take_network_checks(&mut self) -> usize {
        0
    }
}

/// 门面统一输出；字段顺序与 TypeScript `SearchOutcome` 对齐。
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchOutcome {
    pub journeys: Vec<Journey>,
    pub views: Vec<JourneyView>,
    pub stats: String,
    pub text: String,
    pub network_notice: String,
    pub mode_title: String,
    pub truncated: bool,
    /// 无方案时的中转枢纽推荐；仅统计两端直达车次。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hubs: Option<Vec<HubRecommendation>>,
    pub data_as_of: String,
    pub travel_date: String,
    pub stale_notice: String,
}

#[derive(Debug, Default)]
struct CancelledIndex {
    on_date: HashMap<String, HashSet<String>>,
    without_date: HashSet<String>,
}

/// 产品搜索入口。
///
/// `data` 必须是调用方已经按乘车日选好的时刻表；`verifier` 只在联网核验时使用。
#[allow(clippy::too_many_arguments)]
pub fn search_product(
    data: &Timetable,
    from: &str,
    to: &str,
    caller_opt: &SearchOptions,
    profile: PerfProfile,
    extras: &SearchExtras,
    mut verifier: Option<&mut dyn StoppedVerifier>,
) -> SearchOutcome {
    let travel_iso = extras.travel_date.trim().to_string();
    let data_as_of = if data.as_of_date.is_empty() {
        data.service_date.clone()
    } else {
        data.as_of_date.clone()
    };
    let stale_notice = stale_notice_for(&travel_iso, &data_as_of);
    let Some(from_id) = resolve_station(data, from) else {
        return empty_outcome(
            format!("没有找到出发站“{from}”。"),
            extras.mode,
            &travel_iso,
            &data_as_of,
            stale_notice,
        );
    };
    let Some(to_id) = resolve_station(data, to) else {
        return empty_outcome(
            format!("没有找到目的站“{to}”。"),
            extras.mode,
            &travel_iso,
            &data_as_of,
            stale_notice,
        );
    };
    if from_id == to_id {
        return empty_outcome(
            "出发站与目的站相同。".to_string(),
            extras.mode,
            &travel_iso,
            &data_as_of,
            stale_notice,
        );
    }
    search_product_ids(
        data,
        &[from_id],
        &[to_id],
        from,
        to,
        caller_opt,
        profile,
        extras,
        verifier
            .as_mut()
            .map(|value| &mut **value as &mut dyn StoppedVerifier),
    )
}

/// 单侧候选名称上限；城市展开后的车站数不受此限制。
pub const MAX_CANDIDATE_NAMES: usize = 4;

/// 候选集合产品入口；`city_index` 由宿主层按 12306 城市索引加载。
#[allow(clippy::too_many_arguments)]
pub fn search_product_set(
    data: &Timetable,
    from: &[String],
    to: &[String],
    city_index: &BTreeMap<String, Vec<String>>,
    caller_opt: &SearchOptions,
    profile: PerfProfile,
    extras: &SearchExtras,
    mut verifier: Option<&mut dyn StoppedVerifier>,
) -> SearchOutcome {
    let travel_iso = extras.travel_date.trim().to_string();
    let data_as_of = if data.as_of_date.is_empty() {
        data.service_date.clone()
    } else {
        data.as_of_date.clone()
    };
    let stale_notice = stale_notice_for(&travel_iso, &data_as_of);
    let from_ids = match resolve_candidate_ids(data, from, city_index, "出发") {
        Ok(ids) => ids,
        Err(message) => {
            return empty_outcome(message, extras.mode, &travel_iso, &data_as_of, stale_notice);
        }
    };
    let to_ids = match resolve_candidate_ids(data, to, city_index, "目的") {
        Ok(ids) => ids,
        Err(message) => {
            return empty_outcome(message, extras.mode, &travel_iso, &data_as_of, stale_notice);
        }
    };
    if from_ids.len() == 1 && to_ids.len() == 1 && from_ids[0] == to_ids[0] {
        return empty_outcome(
            "出发站与目的站相同。".to_string(),
            extras.mode,
            &travel_iso,
            &data_as_of,
            stale_notice,
        );
    }
    let from_label = from.join(" / ");
    let to_label = to.join(" / ");
    search_product_ids(
        data,
        &from_ids,
        &to_ids,
        &from_label,
        &to_label,
        caller_opt,
        profile,
        extras,
        verifier
            .as_mut()
            .map(|value| &mut **value as &mut dyn StoppedVerifier),
    )
}

fn resolve_candidate_ids(
    data: &Timetable,
    names: &[String],
    city_index: &BTreeMap<String, Vec<String>>,
    side: &str,
) -> Result<Vec<usize>, String> {
    if names.is_empty() {
        return Err(format!("{side}候选不能为空。"));
    }
    if names.len() > MAX_CANDIDATE_NAMES {
        return Err(format!(
            "{side}候选最多 {MAX_CANDIDATE_NAMES} 个名称，当前 {} 个。",
            names.len()
        ));
    }
    let mut seen_names = HashSet::new();
    let mut ids = Vec::new();
    for raw in names {
        let name = raw.trim();
        if name.is_empty() {
            return Err(format!("{side}候选中存在空名称。"));
        }
        if !seen_names.insert(name) {
            return Err(format!("{side}候选“{name}”重复。"));
        }
        let mut matched = false;
        if let Some(stations) = city_index.get(name) {
            for station_name in stations {
                if let Some(id) = resolve_station(data, station_name) {
                    if !ids.contains(&id) {
                        ids.push(id);
                    }
                    matched = true;
                }
            }
        }
        if !matched {
            let Some(id) = resolve_station(data, name) else {
                return Err(format!("没有找到{side}候选“{name}”。"));
            };
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    if ids.is_empty() {
        return Err(format!("没有找到可用的{side}候选站。"));
    }
    Ok(ids)
}

#[allow(clippy::too_many_arguments)]
fn search_product_ids(
    data: &Timetable,
    from_ids: &[usize],
    to_ids: &[usize],
    from: &str,
    to: &str,
    caller_opt: &SearchOptions,
    profile: PerfProfile,
    extras: &SearchExtras,
    mut verifier: Option<&mut dyn StoppedVerifier>,
) -> SearchOutcome {
    let mut opt = caller_opt.clone();
    let mode = extras.mode;
    let slack = extras.slack.max(0);
    let travel_iso = extras.travel_date.trim().to_string();
    let network_enabled = extras.network_enabled();
    let data_as_of = if data.as_of_date.is_empty() {
        data.service_date.clone()
    } else {
        data.as_of_date.clone()
    };
    let stale_notice = stale_notice_for(&travel_iso, &data_as_of);

    let cancelled = collect_cancelled(data);
    if network_enabled {
        opt.keep_cancelled = true;
    } else {
        apply_offline_cancellations_to(&cancelled, &mut opt);
    }

    let attempts = if network_enabled { 16 } else { 1 };
    let mut journeys: Vec<Journey> = Vec::new();
    let mut stats = String::new();
    let mut truncated = false;
    let mut tight = TightTransfers::new();
    let mut stopped_schedules = HashSet::new();
    let mut online_checks = 0usize;

    for _ in 0..attempts {
        match mode {
            SearchMode::Multi => {
                let options = build_multi_options(&opt, profile, slack);
                let result = MultiTransferSearch::new(data).search_set(from_ids, to_ids, &options);
                journeys = result.journeys;
                stats = result.stats;
                truncated = result.truncated;
            }
            SearchMode::Split => {
                let options = build_split_options(&opt, profile, slack);
                let result = SegmentSplitSearch::new(data).search_set(from_ids, to_ids, &options);
                journeys = result.journeys;
                stats = result.stats;
                truncated = false;
            }
            SearchMode::Normal => {
                let result = crate::search::search_set_with_stats(data, from_ids, to_ids, &opt);
                journeys = result.journeys;
                stats = result.stats;
                truncated = false;
                if slack > 0 && opt.min_transfer_minutes >= 6 {
                    tight.merge_tight_set(&mut journeys, data, from_ids, to_ids, &opt, slack);
                }
            }
        }
        if journeys.is_empty() || !network_enabled || travel_iso.is_empty() {
            break;
        }
        let Some(online) = verifier.as_mut() else {
            break;
        };
        let axis = if data.windowed {
            travel_iso.as_str()
        } else {
            ""
        };
        let by_day = collect_journey_codes_by_day(&journeys, axis);
        let mut found: HashSet<String> = HashSet::new();
        for (day, codes) in by_day {
            let service_date = add_days_iso(&travel_iso, day);
            if service_date.is_empty() {
                continue;
            }
            let mut normal = Vec::new();
            let mut cancelled_codes = Vec::new();
            for code in codes {
                if is_cancelled_code(&code, &service_date, &cancelled) {
                    cancelled_codes.push(code);
                } else {
                    normal.push(code);
                }
            }
            if !normal.is_empty() {
                collect_schedule_keys(
                    online.find_stopped(&normal, &service_date),
                    &service_date,
                    &mut found,
                );
                online_checks += online.take_network_checks();
            }
            if !cancelled_codes.is_empty() {
                collect_schedule_keys(
                    online.find_not_running(&cancelled_codes, &service_date),
                    &service_date,
                    &mut found,
                );
                online_checks += online.take_network_checks();
            }
        }
        let mut newly_found = false;
        for key in found {
            if stopped_schedules.insert(key.clone()) {
                opt.banned_schedules.insert(key);
                newly_found = true;
            }
        }
        if !newly_found || stopped_schedules.len() > MAX_STOPPED_SCHEDULES {
            break;
        }
    }

    if !stopped_schedules.is_empty() {
        if online_checks > 0 {
            stats.push_str(&format!(
                "，已按 12306 开行日历剔除停运/未确认车 {} 趟",
                stopped_schedules.len()
            ));
        }
        journeys = filter_stopped(&journeys, &stopped_schedules);
    }

    // 换乘次数、出发 / 到达窗与行程约束：三种模式统一出口兜底。
    journeys.retain(|journey| keep_journey(journey, &opt));

    let from_name = from.to_string();
    let to_name = to.to_string();
    let base_day = data.windowed.then_some(0);
    let views: Vec<JourneyView> = journeys
        .iter()
        .enumerate()
        .map(|(index, journey)| {
            build_journey_view(
                journey,
                data,
                JourneyViewOptions {
                    index: Some(index + 1),
                    base_day,
                    tight: tight.tight_transfer(journey),
                },
            )
        })
        .collect();
    let text = if mode != SearchMode::Normal {
        format_mode_result(
            mode.title(),
            &from_name,
            &to_name,
            &views,
            &stats,
            &opt,
            &data_as_of,
            &stale_notice,
        )
    } else {
        let soft_only_count = soft_only_count(data, opt.bed_rules.as_ref());
        format_result(
            &from_name,
            &to_name,
            &views,
            &stats,
            &opt,
            None,
            &data_as_of,
            soft_only_count,
            &stale_notice,
            Some(&tight),
        )
    };

    let hubs = if journeys.is_empty() && from_ids.len() == 1 && to_ids.len() == 1 {
        let from_id = from_ids[0];
        let to_id = to_ids[0];
        let found = HubRecommender::new(data).recommend(
            from_id,
            to_id,
            &HubRecommendOptions {
                allowed_types: opt.allowed_types.clone(),
                banned: opt.banned.clone(),
                include_same_city_at_origin: opt.include_same_city_at_start,
                include_same_city_at_destination: opt
                    .include_same_city_at_destination
                    .then_some(true),
                ..HubRecommendOptions::default()
            },
        );
        (!found.is_empty()).then_some(found)
    } else {
        None
    };

    let network_notice = if network_enabled {
        String::new()
    } else if extras.can_network && !travel_iso.is_empty() {
        "当前未做 12306 停运核验，结果基于离线数据".to_string()
    } else {
        "当前环境未联网核验，结果基于内置数据".to_string()
    };

    SearchOutcome {
        journeys,
        views,
        stats,
        text,
        network_notice,
        mode_title: mode.title().to_string(),
        truncated,
        hubs,
        data_as_of,
        travel_date: travel_iso,
        stale_notice,
    }
}

/// 把离线标记的停运车次写入查询屏蔽集合；返回写入的条数。
pub fn apply_offline_cancellations(data: &Timetable, opt: &mut SearchOptions) -> usize {
    let cancelled = collect_cancelled(data);
    apply_offline_cancellations_to(&cancelled, opt)
}

/// 过滤包含停运车次的行程：按服务日键或 base code 命中即丢弃。
pub fn filter_stopped(journeys: &[Journey], stopped_schedules: &HashSet<String>) -> Vec<Journey> {
    journeys
        .iter()
        .filter(|journey| {
            !journey.legs.iter().any(|leg| {
                let key = schedule_key(&leg.code, &leg.service_date);
                let base = base_code(&leg.code);
                (!key.is_empty() && stopped_schedules.contains(&key))
                    || (!base.is_empty() && stopped_schedules.contains(&base))
            })
        })
        .cloned()
        .collect()
}

/// 按乘车日偏移分组结果涉及的车次；`axis_date` 非空时优先用每段服务日。
pub fn collect_journey_codes_by_day(
    journeys: &[Journey],
    axis_date: &str,
) -> BTreeMap<i32, Vec<String>> {
    let mut by_day: BTreeMap<i32, HashSet<String>> = BTreeMap::new();
    for journey in journeys {
        for leg in &journey.legs {
            let code = base_code(&leg.code);
            if code.is_empty() {
                continue;
            }
            let day = if !axis_date.is_empty() && !leg.service_date.is_empty() {
                days_between_iso(axis_date, &leg.service_date)
            } else {
                leg.dep_abs.div_euclid(1440)
            };
            by_day.entry(day).or_default().insert(code);
        }
    }
    by_day
        .into_iter()
        .map(|(day, codes)| (day, codes.into_iter().collect()))
        .collect()
}

/// 按出发日分组去重后的车次码，保持日为键、车次去重。
pub fn collect_journey_codes(journeys: &[Journey]) -> Vec<String> {
    let mut by_day: BTreeMap<i32, HashSet<String>> = BTreeMap::new();
    for journey in journeys {
        for leg in &journey.legs {
            let code = base_code(&leg.code);
            if code.is_empty() {
                continue;
            }
            by_day
                .entry(leg.dep_abs.div_euclid(1440))
                .or_default()
                .insert(code);
        }
    }
    by_day
        .into_values()
        .flat_map(|codes| codes.into_iter())
        .collect()
}

fn collect_cancelled(data: &Timetable) -> CancelledIndex {
    let mut index = CancelledIndex::default();
    for train in &data.trains {
        if !train.cancelled {
            continue;
        }
        let code = base_code(&train.code);
        if code.is_empty() {
            continue;
        }
        if train.service_date.is_empty() {
            index.without_date.insert(code);
        } else {
            index
                .on_date
                .entry(train.service_date.clone())
                .or_default()
                .insert(code);
        }
    }
    index
}

fn apply_offline_cancellations_to(index: &CancelledIndex, opt: &mut SearchOptions) -> usize {
    let mut count = 0;
    for (service_date, codes) in &index.on_date {
        for code in codes {
            let key = schedule_key(code, service_date);
            if !key.is_empty() {
                opt.banned_schedules.insert(key);
                count += 1;
            }
        }
    }
    for code in &index.without_date {
        if !opt.banned.contains(code) {
            opt.banned.push(code.clone());
        }
        count += 1;
    }
    count
}

fn is_cancelled_code(code: &str, service_date: &str, index: &CancelledIndex) -> bool {
    let base = base_code(code);
    if base.is_empty() {
        return false;
    }
    if !service_date.is_empty() {
        return index
            .on_date
            .get(service_date)
            .is_some_and(|codes| codes.contains(&base));
    }
    index.without_date.contains(&base)
}

fn collect_schedule_keys(codes: HashSet<String>, service_date: &str, target: &mut HashSet<String>) {
    for code in codes {
        let key = schedule_key(&code, service_date);
        if !key.is_empty() {
            target.insert(key);
        }
    }
}

fn keep_journey(journey: &Journey, opt: &SearchOptions) -> bool {
    if journey.transfer_count() > opt.max_transfers {
        return false;
    }
    if !pass_departure(journey.first_dep, opt) {
        return false;
    }
    if has_arrival_limit(opt) && !pass_arrival(journey.arrival, journey.first_dep, opt) {
        return false;
    }
    pass_journey_constraints(journey, opt)
}

fn soft_only_count(data: &Timetable, rules: Option<&SeatRules>) -> usize {
    let default_rules = SeatRules::default();
    let rules = rules.unwrap_or(&default_rules);
    data.trains
        .iter()
        .filter(|train| rules.is_soft_only(&train.code))
        .count()
}

fn stale_notice_for(travel_iso: &str, as_of: &str) -> String {
    if travel_iso.is_empty() || as_of == travel_iso {
        return String::new();
    }
    if as_of.is_empty() {
        return format!(
            "当前没有 {travel_iso} 的时刻表，使用内置离线数据，车次可能已停运或时刻已调整。"
        );
    }
    format!("当前没有 {travel_iso} 的时刻表，使用 {as_of} 快照，车次可能已停运或时刻已调整。")
}

fn empty_outcome(
    notice: String,
    mode: SearchMode,
    travel_date: &str,
    data_as_of: &str,
    stale_notice: String,
) -> SearchOutcome {
    SearchOutcome {
        network_notice: notice,
        mode_title: mode.title().to_string(),
        data_as_of: data_as_of.to_string(),
        travel_date: travel_date.to_string(),
        stale_notice,
        ..SearchOutcome::default()
    }
}

#[cfg(test)]
mod tests;
