//! 多换乘束搜索：优先堆换乘次数，总时长必须在上限内。
//!
//! 移植自 TypeScript `packages/core/src/multiTransfer.ts`。搜索过程只做纯计算，
//! 时刻表由调用方注入；同城接驳、屏蔽车次、卧铺规则与到达窗语义与基准一致。

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use crate::city_link::haversine;
use crate::search::{pass_bed_rule_fields, type_allowed};
use crate::service_calendar::schedule_key;
use crate::types::{CityLeg, CityLinkSource, Journey, Leg, SequenceItem, Timetable, Train};

mod runner;

use runner::Runner;

const HIGH_SPEED_TYPES: [char; 5] = ['X', 'G', 'D', 'C', 'S'];
const MAX_EXPANDED_RETRIES: usize = 4000;

/// 多换乘（束搜索）参数；默认值与 TypeScript `MultiOptions` 一致。
#[derive(Debug, Clone)]
pub struct MultiOptions {
    pub max_transfers: usize,
    pub min_transfers: usize,
    pub min_transfer_minutes: i32,
    pub max_total_minutes: i32,
    pub max_wait_minutes: i32,
    pub max_alight_stops: usize,
    pub top_k: usize,
    pub beam_width: usize,
    /// 允许隔夜衔接；开启后放宽等待 / 总时长，并保留长线枢纽状态。
    pub allow_overnight_transfer: bool,
    /// 确定性展开预算：状态数上限；0 表示不限。
    pub max_expanded_states: usize,
    /// 墙钟硬中断：仅异常保护，正常终止由 `max_expanded_states` 决定。
    pub search_seconds: i32,
    pub depart_earliest: i32,
    pub depart_latest: i32,
    pub allowed_types: HashSet<char>,
    pub banned: Vec<String>,
    /// 按服务日屏蔽的稳定键：`service_date:base_train_code`。
    pub banned_schedules: HashSet<String>,
    pub max_arrival_days: i32,
    pub arrive_earliest: i32,
    pub arrive_latest: i32,
    /// 最晚到达只匹配出发当天；与 `arrive_next_day` 互斥。
    pub arrive_same_day: bool,
    pub arrive_next_day: bool,
    pub allow_same_city_transfer: bool,
    pub include_same_city_at_start: bool,
    /// 接受目的城市任一车站；不把入城同城接驳算作到达。
    pub include_same_city_at_destination: bool,
    pub restrict_transfers: bool,
    pub transfer_stations: HashSet<usize>,
    pub must_pass_stations: Vec<usize>,
    pub bed_rules: Option<crate::seat_rules::SeatRules>,
    pub exclude_no_hard_seat: bool,
    pub exclude_all_soft_sleeper: bool,
}

impl Default for MultiOptions {
    fn default() -> Self {
        Self {
            max_transfers: 3,
            min_transfers: 3,
            min_transfer_minutes: 8,
            max_total_minutes: 24 * 60,
            max_wait_minutes: 240,
            max_alight_stops: 14,
            top_k: 12,
            beam_width: 4000,
            allow_overnight_transfer: false,
            max_expanded_states: 5_000_000,
            search_seconds: 30,
            depart_earliest: 0,
            depart_latest: 1439,
            allowed_types: HashSet::new(),
            banned: Vec::new(),
            banned_schedules: HashSet::new(),
            max_arrival_days: 3,
            arrive_earliest: 0,
            arrive_latest: 1439,
            arrive_same_day: false,
            arrive_next_day: false,
            allow_same_city_transfer: true,
            include_same_city_at_start: false,
            include_same_city_at_destination: false,
            restrict_transfers: false,
            transfer_stations: HashSet::new(),
            must_pass_stations: Vec::new(),
            bed_rules: None,
            exclude_no_hard_seat: false,
            exclude_all_soft_sleeper: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct MultiResult {
    pub journeys: Vec<Journey>,
    pub stats: String,
    pub truncated: bool,
}

/// 站级发车索引：站 ID → 按发车绝对分钟升序的 (trainIdx, stopIdx, dep)。
struct StationIndex {
    train: Vec<Vec<usize>>,
    stop: Vec<Vec<usize>>,
    time: Vec<Vec<i32>>,
}

impl StationIndex {
    fn build(data: &Timetable) -> Self {
        let mut entries: Vec<Vec<(i32, usize, usize)>> =
            (0..data.stations.len()).map(|_| Vec::new()).collect();
        for (train_id, train) in data.trains.iter().enumerate() {
            for (stop_idx, stop) in train.stops.iter().enumerate() {
                if let Some(list) = entries.get_mut(stop.station) {
                    list.push((stop.dep, train_id, stop_idx));
                }
            }
        }
        let mut train = vec![Vec::new(); data.stations.len()];
        let mut stop = vec![Vec::new(); data.stations.len()];
        let mut time = vec![Vec::new(); data.stations.len()];
        for (station, mut list) in entries.into_iter().enumerate() {
            list.sort_by_key(|&(dep, _, _)| dep);
            for (dep, train_id, stop_idx) in list {
                train[station].push(train_id);
                stop[station].push(stop_idx);
                time[station].push(dep);
            }
        }
        Self { train, stop, time }
    }
}

fn lower_bound(times: &[i32], value: i32) -> usize {
    let mut lo = 0;
    let mut hi = times.len();
    while lo < hi {
        let mid = (lo + hi) / 2;
        if times[mid] < value {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}

#[derive(Debug, Clone)]
pub struct TailBanRule {
    pub type_char: char,
    pub min: i64,
    pub max: i64,
    pub match_any: bool,
    pub tail: String,
}

/// 支持尾缀的屏蔽规则解析：`G1234A`、`K1-99`、`Z9830-9999`。
pub fn parse_multi_bans(items: &[String]) -> Vec<TailBanRule> {
    let mut rules = Vec::new();
    for item in items {
        let text = item.trim().to_uppercase();
        for token in
            text.split(|ch: char| matches!(ch, ',' | '，' | ';' | '；') || ch.is_whitespace())
        {
            if token.is_empty() {
                continue;
            }
            let mut chars = token.chars();
            let Some(type_char) = chars.next() else {
                continue;
            };
            if !type_char.is_ascii_uppercase() {
                continue;
            }
            let rest: String = chars.collect();
            let mut rule = TailBanRule {
                type_char,
                min: -1,
                max: 99999,
                match_any: false,
                tail: String::new(),
            };
            match rest.find('-') {
                None => {
                    let (number, tail) = split_number(&rest);
                    rule.min = number;
                    rule.max = number;
                    rule.tail = tail;
                    rule.match_any = number < 0;
                }
                Some(dash) => {
                    let (min, tail) = split_number(&rest[..dash]);
                    let (max, _) = split_number(&rest[dash + 1..]);
                    rule.min = min;
                    rule.max = if max < 0 { 99999 } else { max };
                    rule.tail = tail;
                    rule.match_any = min < 0 && max < 0;
                }
            }
            rules.push(rule);
        }
    }
    rules
}

fn split_number(text: &str) -> (i64, String) {
    let mut end = 0;
    for (index, ch) in text.char_indices() {
        if ch.is_ascii_digit() {
            end = index + ch.len_utf8();
        } else {
            break;
        }
    }
    if end == 0 {
        return (-1, String::new());
    }
    let number = text[..end].parse::<i64>().unwrap_or(-1);
    (number, text[end..].to_string())
}

fn is_banned(train: &Train, rules: &[TailBanRule], banned_schedules: &HashSet<String>) -> bool {
    if !banned_schedules.is_empty() {
        let key = schedule_key(&train.code, &train.service_date);
        if !key.is_empty() && banned_schedules.contains(&key) {
            return true;
        }
    }
    rules.iter().any(|rule| {
        if rule.type_char != train.type_char {
            return false;
        }
        if rule.match_any {
            return true;
        }
        if train.number_value < rule.min || train.number_value > rule.max {
            return false;
        }
        if !rule.tail.is_empty() && !rule.tail.eq_ignore_ascii_case(&train.tail) {
            return false;
        }
        true
    })
}

#[derive(Debug, Clone)]
struct MultiState {
    station: usize,
    time: i32,
    trips: usize,
    first_dep: i32,
    parent: Option<usize>,
    train_id: Option<usize>,
    board_idx: usize,
    alight_idx: usize,
    board_station: Option<usize>,
    dep_abs: i32,
    city_from: Option<usize>,
    city_to: Option<usize>,
    city_minutes: i32,
    city_source: Option<CityLinkSource>,
}

impl MultiState {
    fn city(
        station: usize,
        time: i32,
        trips: usize,
        first_dep: i32,
        parent: usize,
        from: usize,
        link: &crate::types::CityLink,
    ) -> Self {
        Self {
            station,
            time,
            trips,
            first_dep,
            parent: Some(parent),
            train_id: None,
            board_idx: 0,
            alight_idx: 0,
            board_station: None,
            dep_abs: 0,
            city_from: Some(from),
            city_to: Some(station),
            city_minutes: link.minutes,
            city_source: Some(link.source),
        }
    }
}

/// 极限换乘搜索：优先堆换乘次数，总时长必须在上限内。同步纯计算。
pub struct MultiTransferSearch<'a> {
    data: &'a Timetable,
}

impl<'a> MultiTransferSearch<'a> {
    pub fn new(data: &'a Timetable) -> Self {
        Self { data }
    }

    pub fn search(&self, from_id: usize, to_id: usize, opt: &MultiOptions) -> MultiResult {
        self.search_destinations(from_id, &[to_id], opt)
    }

    /// 候选集合搜索：起点集合逐个展开，终点并集共享；不生成出发端同城接驳。
    pub fn search_set(
        &self,
        from_ids: &[usize],
        to_ids: &[usize],
        opt: &MultiOptions,
    ) -> MultiResult {
        if from_ids.len() == 1 {
            return self.search_destinations(from_ids[0], to_ids, opt);
        }
        let mut journeys = Vec::new();
        let mut seen = HashSet::new();
        let mut truncated = false;
        for &from_id in from_ids {
            let destinations: Vec<usize> = to_ids
                .iter()
                .copied()
                .filter(|&to_id| to_id != from_id)
                .collect();
            if destinations.is_empty() {
                continue;
            }
            let result = self.search_destinations(from_id, &destinations, opt);
            truncated |= result.truncated;
            for journey in result.journeys {
                if seen.insert(journey.signature()) {
                    journeys.push(journey);
                }
            }
        }
        journeys.sort_by(|a, b| {
            b.transfer_count()
                .cmp(&a.transfer_count())
                .then_with(|| a.duration().cmp(&b.duration()))
        });
        journeys.truncate(opt.top_k);
        MultiResult {
            stats: format!(
                "候选 {} 条（{} 个起点合并）",
                journeys.len(),
                from_ids.len()
            ),
            journeys,
            truncated,
        }
    }

    fn search_destinations(
        &self,
        from_id: usize,
        to_ids: &[usize],
        opt: &MultiOptions,
    ) -> MultiResult {
        if from_id >= self.data.stations.len()
            || to_ids
                .iter()
                .any(|&to_id| to_id >= self.data.stations.len())
        {
            return MultiResult {
                journeys: Vec::new(),
                stats: empty_stats(),
                truncated: false,
            };
        }
        let index = StationIndex::build(self.data);
        let bans = parse_multi_bans(&opt.banned);
        let mut destinations: HashSet<usize> = HashSet::new();
        for &to_id in to_ids {
            destinations.extend(crate::search::destination_stations(
                self.data,
                to_id,
                opt.include_same_city_at_destination,
            ));
        }
        let dist = compute_dist(self.data, &destinations);
        let deadline = Instant::now() + Duration::from_secs(opt.search_seconds.max(5) as u64);
        let root = MultiState {
            station: from_id,
            time: opt.depart_earliest,
            trips: 0,
            first_dep: -1,
            parent: None,
            train_id: None,
            board_idx: 0,
            alight_idx: 0,
            board_station: None,
            dep_abs: 0,
            city_from: None,
            city_to: None,
            city_minutes: 0,
            city_source: None,
        };
        let mut runner = Runner {
            data: self.data,
            index: &index,
            opt,
            bans,
            dist,
            states: vec![root],
            solutions: Vec::new(),
            expanded: 0,
            stopped_by_states: false,
            stopped_by_time: false,
            deadline,
        };

        let mut beam = vec![0usize];
        if opt.include_same_city_at_start {
            beam.extend(runner.with_city(&beam.clone()));
        }
        let mut max_reached = 0;
        let rounds = (opt.max_transfers + 1).clamp(1, 40);
        for _ in 0..rounds {
            if beam.is_empty() {
                break;
            }
            let expanded = runner.expand(&beam);
            if expanded.is_empty() {
                break;
            }
            max_reached = max_reached.max(runner.collect(&expanded, &destinations));

            // 先剪枝再做同城松弛：同城边是附加边，只对能留在束里的状态展开。
            let kept = runner.prune(&expanded);
            let city = runner.with_city(&kept);
            max_reached = max_reached.max(runner.collect(&city, &destinations));
            let mut next = kept.clone();
            next.extend(city);
            beam = runner.prune(&next);
        }

        let journeys = runner.build_journeys(&runner.solutions);
        let expanded = runner.expanded;
        let stopped_by_states = runner.stopped_by_states;
        let stopped_by_time = runner.stopped_by_time;
        let state_limit = runner.state_limit();
        let mut stats = format!(
            "展开 {expanded} 个状态（单线程确定性展开），本次最多换乘 {max_reached} 次，候选 {} 条",
            journeys.len()
        );
        if stopped_by_states {
            stats.push_str(&format!("；已达到状态上限 {state_limit}，结果可能不完整"));
        }
        if stopped_by_time {
            stats.push_str("；已达到时间硬上限，结果可能不完整");
        }
        MultiResult {
            truncated: stopped_by_states || stopped_by_time,
            journeys,
            stats,
        }
    }
}

fn empty_stats() -> String {
    "展开 0 个状态（单线程确定性展开），本次最多换乘 0 次，候选 0 条".to_string()
}

fn compute_dist(data: &Timetable, destinations: &HashSet<usize>) -> Vec<i32> {
    data.stations
        .iter()
        .map(|station| {
            let mut best = -1;
            for &to_id in destinations {
                let dest = &data.stations[to_id];
                if !station.has_coord || !dest.has_coord {
                    continue;
                }
                let km = haversine(station.lon, station.lat, dest.lon, dest.lat).floor() as i32;
                if best < 0 || km < best {
                    best = km;
                }
            }
            best
        })
        .collect()
}

impl std::fmt::Debug for MultiTransferSearch<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("MultiTransferSearch").finish()
    }
}

#[cfg(test)]
mod tests;
