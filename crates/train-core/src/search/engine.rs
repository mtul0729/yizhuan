use std::collections::HashSet;

use crate::journey_filter::{
    has_arrival_limit, pass_arrival, pass_departure, pass_filter, pass_must_pass_stations,
};
use crate::types::{CityLeg, CityLinkSource, Journey, Leg, SequenceItem, Timetable};

use super::SearchOptions;
use super::rules::{is_banned, parse_bans, pass_bed_rule, type_allowed};

const NO_DEPART: i32 = -1_000_000;
const CITY_PASSES: usize = 3;
/// 终点候选安全上限：远高于产品 `top_k` 上限，只用于防止极端数据撑爆标签池。
const MAX_TERMINAL_LABELS: usize = 1000;
/// 活跃站不超过该数量时，用站级倒排表求首个可上车站；再多样车扫描更划算。
const INDEX_ACTIVE_STATION_LIMIT: usize = 64;
const NO_LABEL: LabelId = LabelId::MAX;
const NO_TRAIN: u32 = u32::MAX;
const NO_STATION: u32 = u32::MAX;
const NO_STATION16: u16 = u16::MAX;
const FLAG_FROM_START: u8 = 1;
/// 仍可能到达合法终点的标签才有资格做中间站支配比较。
const FLAG_ELIGIBLE: u8 = 2;
/// 已构成完整行程、且满足出发/到达窗口的标签才能做终点支配比较。
const FLAG_ELIGIBLE_TERMINAL: u8 = 4;

pub(super) type LabelId = u32;

#[derive(Debug)]
struct Label {
    arr: i32,
    first_dep: i32,
    day_offset: i32,
    city_minutes: i32,
    pred: LabelId,
    train_id: u32,
    city_from: u32,
    city_to: u32,
    board_idx: u32,
    alight_idx: u32,
    to_station: u16,
    trips: u16,
    high_speed_legs: u16,
    city_source: u8,
    flags: u8,
}

const _: () = assert!(std::mem::size_of::<Label>() <= 48);

impl Label {
    fn pred(&self) -> Option<LabelId> {
        (self.pred != NO_LABEL).then_some(self.pred)
    }

    fn train_id(&self) -> Option<usize> {
        (self.train_id != NO_TRAIN).then_some(self.train_id as usize)
    }

    fn city_from(&self) -> Option<usize> {
        (self.city_from != NO_STATION).then_some(self.city_from as usize)
    }

    fn city_to(&self) -> Option<usize> {
        (self.city_to != NO_STATION).then_some(self.city_to as usize)
    }

    fn to_station(&self) -> Option<usize> {
        (self.to_station != NO_STATION16).then_some(self.to_station as usize)
    }

    fn city_source(&self) -> Option<CityLinkSource> {
        match self.city_source {
            1 => Some(CityLinkSource::Local),
            2 => Some(CityLinkSource::LocalPublic),
            3 => Some(CityLinkSource::Official),
            4 => Some(CityLinkSource::Auto),
            _ => None,
        }
    }

    fn is_from_start(&self) -> bool {
        self.flags & FLAG_FROM_START != 0
    }
}

#[derive(Debug, Default)]
pub(super) struct LabelStore {
    labels: Vec<Label>,
}

/// 每个车站的停站倒排表，按 `(车次, 停站序号)` 展开。
///
/// 只用于活跃车站较少时快速求每个车次的首个可上车站，避免逐车扫描
/// 整段前缀；索引在整次候选集合查询中只构建一次。
pub(super) struct StationIndex {
    offsets: Vec<u32>,
    entries: Vec<(u32, u32)>,
}

impl StationIndex {
    pub(super) fn build(data: &Timetable) -> Self {
        let mut offsets = vec![0u32; data.stations.len() + 1];
        for train in &data.trains {
            for stop in &train.stops {
                offsets[stop.station + 1] += 1;
            }
        }
        for index in 1..offsets.len() {
            offsets[index] += offsets[index - 1];
        }
        let mut cursor = offsets[..data.stations.len()].to_vec();
        let mut entries = vec![(0, 0); offsets[data.stations.len()] as usize];
        for (train_id, train) in data.trains.iter().enumerate() {
            for (stop_idx, stop) in train.stops.iter().enumerate() {
                let slot = &mut cursor[stop.station];
                entries[*slot as usize] = (train_id as u32, stop_idx as u32);
                *slot += 1;
            }
        }
        Self { offsets, entries }
    }

    fn at(&self, station: usize) -> &[(u32, u32)] {
        &self.entries[self.offsets[station] as usize..self.offsets[station + 1] as usize]
    }
}

#[derive(Clone, Copy)]
pub(super) struct SearchContext<'a> {
    opt: &'a SearchOptions,
    terminal_targets: &'a [bool],
    index: Option<&'a StationIndex>,
}

impl<'a> SearchContext<'a> {
    pub(super) fn new(
        opt: &'a SearchOptions,
        terminal_targets: &'a [bool],
        index: Option<&'a StationIndex>,
    ) -> Self {
        Self {
            opt,
            terminal_targets,
            index,
        }
    }
}

impl LabelStore {
    fn push(&mut self, mut label: Label, opt: &SearchOptions) -> LabelId {
        let reachable = label_can_reach_feasible_final(&label, opt);
        if reachable {
            label.flags |= FLAG_ELIGIBLE;
            if label_meets_terminal_window(&label, opt) {
                label.flags |= FLAG_ELIGIBLE_TERMINAL;
            }
        }
        let id = LabelId::try_from(self.labels.len()).expect("标签池超过 u32 上限");
        self.labels.push(label);
        id
    }

    pub(super) fn push_root(&mut self, start: i32, opt: &SearchOptions) -> LabelId {
        let label = root_label(start);
        self.push(label, opt)
    }

    fn get(&self, id: LabelId) -> &Label {
        &self.labels[id as usize]
    }
}

/// 搜索根标签：尚未上车，出发时间由查询窗口决定。
fn root_label(start: i32) -> Label {
    Label {
        arr: start,
        first_dep: NO_DEPART,
        trips: 0,
        pred: NO_LABEL,
        train_id: NO_TRAIN,
        board_idx: 0,
        alight_idx: 0,
        to_station: NO_STATION16,
        day_offset: 0,
        city_from: NO_STATION,
        city_to: NO_STATION,
        city_minutes: 0,
        city_source: 0,
        flags: FLAG_FROM_START,
        high_speed_legs: 0,
    }
}

pub(super) fn expand_round(
    data: &Timetable,
    store: &mut LabelStore,
    prev: &[Vec<LabelId>],
    cur: &mut [Vec<LabelId>],
    cur_terminal: &mut [Vec<LabelId>],
    origin: usize,
    ctx: SearchContext<'_>,
) {
    let opt = ctx.opt;
    let bans = parse_bans(&opt.banned);
    let windowed = data.windowed;
    // 窗口模式下首段只能上查询日当天的车，后续服务日只用于跨日换乘。
    let first_board_limit = if windowed { 1440 } else { i32::MAX };
    let first_active = first_active_stops(data, prev, ctx.index);

    for (train_id, train) in data.trains.iter().enumerate() {
        let start = first_active[train_id];
        if start == usize::MAX
            || (train.cancelled && !opt.keep_cancelled)
            || !type_allowed(train.type_char, &opt.allowed_types)
            || is_banned(train, &bans, &opt.banned_schedules)
            || !pass_bed_rule(&train.code, opt)
        {
            continue;
        }
        let mut best_day = i32::MAX;
        let mut best_pred: Option<LabelId> = None;
        let mut best_board: Option<usize> = None;

        for index in start..train.stops.len() {
            let station = train.stops[index].station;
            if let (Some(board), Some(pred_id)) = (best_board, best_pred) {
                let pred = store.get(pred_id);
                let dep_abs = train.stops[board].dep + best_day * 1440;
                let first_dep = if pred.first_dep > NO_DEPART {
                    pred.first_dep
                } else {
                    dep_abs
                };
                let label = Label {
                    arr: train.stops[index].arr + best_day * 1440,
                    first_dep,
                    trips: pred.trips + 1,
                    pred: pred_id,
                    train_id: train_id as u32,
                    board_idx: board as u32,
                    alight_idx: index as u32,
                    to_station: station as u16,
                    day_offset: best_day * 1440,
                    city_from: NO_STATION,
                    city_to: NO_STATION,
                    city_minutes: 0,
                    city_source: 0,
                    flags: 0,
                    high_speed_legs: pred.high_speed_legs
                        + u16::from(opt.high_speed_types.contains(&train.type_char)),
                };
                let blocked = station == origin || chain_has_station(store, pred_id, station);
                if !blocked && label_can_be_added(store, cur, cur_terminal, station, &label, ctx) {
                    let label_id = store.push(label, opt);
                    add_label(store, cur, cur_terminal, station, label_id, ctx);
                }
            }

            let candidates = &prev[station];
            if candidates.is_empty() {
                continue;
            }
            let dep_abs = train.stops[index].dep;
            let mut pick0: Option<LabelId> = None;
            let mut pick1: Option<LabelId> = None;
            let mut pick1_day = i32::MAX;
            for &candidate in candidates {
                let candidate_label = store.get(candidate);
                if !transfer_allowed(store, candidate, station, opt) {
                    continue;
                }
                if candidate_label.is_from_start() && train.stops[index].dep >= first_board_limit {
                    continue;
                }
                let ready = candidate_label.arr
                    + if candidate_label.is_from_start() {
                        0
                    } else {
                        opt.min_transfer_minutes
                    };
                if ready <= dep_abs {
                    pick0 = better_pick(store, pick0, candidate);
                } else if !windowed {
                    let day = ceil_day_offset(ready - dep_abs);
                    let replaces = day < pick1_day
                        || (day == pick1_day
                            && pick1
                                .is_none_or(|current| is_better_label(store, candidate, current)));
                    if replaces {
                        pick1 = Some(candidate);
                        pick1_day = day;
                    }
                }
            }

            let Some(mut picked) = (if windowed { pick0 } else { pick0.or(pick1) }) else {
                continue;
            };
            if chain_uses_train(store, picked, data.trains[train_id].group_id, data) {
                let mut replacement: Option<LabelId> = None;
                for &candidate in candidates {
                    let candidate_label = store.get(candidate);
                    if !transfer_allowed(store, candidate, station, opt) {
                        continue;
                    }
                    if candidate_label.is_from_start()
                        && train.stops[index].dep >= first_board_limit
                    {
                        continue;
                    }
                    let ready = candidate_label.arr
                        + if candidate_label.is_from_start() {
                            0
                        } else {
                            opt.min_transfer_minutes
                        };
                    if ready > dep_abs
                        || chain_uses_train(store, candidate, data.trains[train_id].group_id, data)
                    {
                        continue;
                    }
                    replacement = better_pick(store, replacement, candidate);
                }
                let Some(next) = replacement else {
                    continue;
                };
                picked = next;
            }
            let picked_label = store.get(picked);
            let ready_final = picked_label.arr
                + if picked_label.is_from_start() {
                    0
                } else {
                    opt.min_transfer_minutes
                };
            let day_k = if windowed {
                0
            } else {
                ceil_day_offset(ready_final - dep_abs)
            };
            let replace_best = day_k < best_day
                || (day_k == best_day
                    && best_pred.is_none_or(|current| is_better_label(store, picked, current)));
            if replace_best {
                best_day = day_k;
                best_pred = Some(picked);
                best_board = Some(index);
            }
        }
    }
}

fn first_active_stops(
    data: &Timetable,
    prev: &[Vec<LabelId>],
    index: Option<&StationIndex>,
) -> Vec<usize> {
    let mut first_active = vec![usize::MAX; data.trains.len()];
    let active_stations = prev.iter().filter(|labels| !labels.is_empty()).count();
    if let Some(index) = index.filter(|_| active_stations <= INDEX_ACTIVE_STATION_LIMIT) {
        for (station, labels) in prev.iter().enumerate() {
            if labels.is_empty() {
                continue;
            }
            for &(train_id, stop_idx) in index.at(station) {
                let train_id = train_id as usize;
                let stop_idx = stop_idx as usize;
                if stop_idx < first_active[train_id] {
                    first_active[train_id] = stop_idx;
                }
            }
        }
    } else {
        for (train_id, train) in data.trains.iter().enumerate() {
            for (stop_idx, stop) in train.stops.iter().enumerate() {
                if !prev[stop.station].is_empty() {
                    first_active[train_id] = stop_idx;
                    break;
                }
            }
        }
    }
    first_active
}

/// 在当前轮标签集合上追加同城接驳边；最多迭代 `CITY_PASSES` 轮。
pub(super) fn expand_city(
    data: &Timetable,
    store: &mut LabelStore,
    labels: &mut [Vec<LabelId>],
    terminal_labels: &mut [Vec<LabelId>],
    origin: usize,
    ctx: SearchContext<'_>,
) {
    let opt = ctx.opt;
    for _ in 0..CITY_PASSES {
        let mut changed = false;
        for station in 0..labels.len() {
            if labels[station].is_empty() {
                continue;
            }
            let links = data.stations[station].links.clone();
            if links.is_empty() {
                continue;
            }
            let sources = labels[station].clone();
            for link in links {
                for &label_id in &sources {
                    let (first_dep, trips, from_start, high_speed_legs) = {
                        let label = store.get(label_id);
                        (
                            label.first_dep,
                            label.trips,
                            label.is_from_start(),
                            label.high_speed_legs,
                        )
                    };
                    let arr = store.get(label_id).arr
                        + link.minutes
                        + if from_start {
                            0
                        } else {
                            opt.min_transfer_minutes
                        };
                    let blocked = link.to == origin || chain_has_station(store, label_id, link.to);
                    let label = Label {
                        arr,
                        first_dep,
                        trips,
                        pred: label_id,
                        train_id: NO_TRAIN,
                        board_idx: 0,
                        alight_idx: 0,
                        to_station: link.to as u16,
                        day_offset: 0,
                        city_from: station as u32,
                        city_to: link.to as u32,
                        city_minutes: link.minutes,
                        city_source: city_source_code(link.source),
                        flags: if from_start { FLAG_FROM_START } else { 0 },
                        high_speed_legs,
                    };
                    if !blocked
                        && label_can_be_added(store, labels, terminal_labels, link.to, &label, ctx)
                    {
                        let id = store.push(label, opt);
                        if add_label(store, labels, terminal_labels, link.to, id, ctx) {
                            changed = true;
                        }
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
}

fn transfer_allowed(
    store: &LabelStore,
    candidate: LabelId,
    board_station: usize,
    opt: &SearchOptions,
) -> bool {
    if !opt.restrict_transfers || opt.transfer_stations.is_empty() {
        return true;
    }
    let label = store.get(candidate);
    if label.trips == 0 {
        return true;
    }
    let alight = match label.train_id() {
        Some(_) => label.to_station(),
        None => label.city_from(),
    };
    if alight.is_some_and(|station| opt.transfer_stations.contains(&station)) {
        return true;
    }
    opt.transfer_stations.contains(&board_station)
}

/// 插入标签并做支配剪枝。
///
/// 只有仍可能满足出口约束的标签才参与支配比较，避免一个会被时间窗过滤掉的
/// 标签淘汰合法候选；终点站不套用中间站的 `max_labels` 上限。
pub(super) fn add_label(
    store: &LabelStore,
    sets: &mut [Vec<LabelId>],
    terminal_sets: &mut [Vec<LabelId>],
    station: usize,
    label_id: LabelId,
    ctx: SearchContext<'_>,
) -> bool {
    // 只有目的站（含同城到达站）的终点集合会被拼装读取；其余站写入终点标签
    // 只会白占内存并拖慢目的站列表的支配扫描。
    let intermediate = insert_label(
        store,
        sets,
        station,
        label_id,
        ctx.opt.max_labels.max(1),
        false,
        ctx,
    );
    let is_terminal = ctx.terminal_targets.get(station).copied().unwrap_or(false);
    let terminal = is_terminal
        && insert_label(
            store,
            terminal_sets,
            station,
            label_id,
            MAX_TERMINAL_LABELS,
            true,
            ctx,
        );
    intermediate || terminal
}

fn insert_label(
    store: &LabelStore,
    sets: &mut [Vec<LabelId>],
    station: usize,
    label_id: LabelId,
    cap: usize,
    terminal: bool,
    ctx: SearchContext<'_>,
) -> bool {
    let opt = ctx.opt;
    let label = store.get(label_id);
    if !label_can_dominate(label, terminal, opt) {
        return false;
    }
    let list = &mut sets[station];
    for &existing_id in list.iter() {
        let existing = store.get(existing_id);
        if !label_is_eligible(existing, terminal) {
            continue;
        }
        if existing.arr <= label.arr
            && existing.first_dep >= label.first_dep
            && existing.trips <= label.trips
        {
            return false;
        }
    }
    list.retain(|&existing_id| {
        let existing = store.get(existing_id);
        !(label_is_eligible(existing, terminal)
            && label.arr <= existing.arr
            && label.first_dep >= existing.first_dep
            && label.trips <= existing.trips)
    });
    let position = list
        .iter()
        .position(|&existing_id| store.get(existing_id).arr > label.arr)
        .unwrap_or(list.len());
    list.insert(position, label_id);
    if list.len() > cap {
        let mut worst = 0;
        for index in 1..list.len() {
            let current = store.get(list[index]);
            let worst_label = store.get(list[worst]);
            if current.arr > worst_label.arr
                || (current.arr == worst_label.arr && current.trips > worst_label.trips)
            {
                worst = index;
            }
        }
        list.remove(worst);
    }
    true
}

/// 入池前预检：该标签是否至少会被中间或终点视图之一接受。
///
/// 只要两个视图都明确会拒绝，标签入池后就不会进入任何列表，也不可能成为
/// 其他标签的前驱，直接跳过即可；判定与 `insert_label` 的接受条件一致，
/// 不模拟上限淘汰，避免改变结果。
fn label_can_be_added(
    store: &LabelStore,
    sets: &[Vec<LabelId>],
    terminal_sets: &[Vec<LabelId>],
    station: usize,
    label: &Label,
    ctx: SearchContext<'_>,
) -> bool {
    if would_insert(store, sets, station, label, false, ctx.opt) {
        return true;
    }
    ctx.terminal_targets.get(station).copied().unwrap_or(false)
        && would_insert(store, terminal_sets, station, label, true, ctx.opt)
}

/// 判定一次 `insert_label` 是否会接受标签，不修改集合。
fn would_insert(
    store: &LabelStore,
    sets: &[Vec<LabelId>],
    station: usize,
    label: &Label,
    terminal: bool,
    opt: &SearchOptions,
) -> bool {
    if !label_can_dominate(label, terminal, opt) {
        return false;
    }
    !sets[station].iter().any(|&existing_id| {
        let existing = store.get(existing_id);
        label_is_eligible(existing, terminal)
            && existing.arr <= label.arr
            && existing.first_dep >= label.first_dep
            && existing.trips <= label.trips
    })
}

/// 标签是否有资格参与支配比较。
///
/// 入池时已把资格算进 `flags`，这里只做位判断，避免在支配扫描里反复计算
/// 时间窗和 `div_euclid`。
fn label_is_eligible(label: &Label, terminal: bool) -> bool {
    let flag = if terminal {
        FLAG_ELIGIBLE_TERMINAL
    } else {
        FLAG_ELIGIBLE
    };
    label.flags & flag != 0
}

/// 计算尚未入池的新标签是否有资格参与支配比较。
fn label_can_dominate(label: &Label, terminal: bool, opt: &SearchOptions) -> bool {
    if !label_can_reach_feasible_final(label, opt) {
        return false;
    }
    !terminal || label_meets_terminal_window(label, opt)
}

/// 终点标签已经构成完整行程，必须直接满足出发 / 到达时间窗与到达日上限，
/// 否则不能淘汰合法候选。
fn label_meets_terminal_window(label: &Label, opt: &SearchOptions) -> bool {
    label.first_dep > NO_DEPART
        && pass_arrival(label.arr, label.first_dep, opt)
        && label.arr.div_euclid(1440) <= opt.max_arrival_days
}

/// 标签是否仍可能通向满足时间窗的终点。
///
/// 中间站的到达时间只会继续变晚，因此超过可达上限的标签可以直接丢弃；
/// 首段出发时间已经固定，违反出发窗的标签同样不必保留。根标签尚未上车，
/// 不对其首段出发做判断。
fn label_can_reach_feasible_final(label: &Label, opt: &SearchOptions) -> bool {
    if label.first_dep > NO_DEPART {
        if !pass_departure(label.first_dep, opt) {
            return false;
        }
        let first_day = label.first_dep.div_euclid(1440);
        let latest = if has_arrival_limit(opt) {
            (first_day + 1) * 1440 + opt.arrive_latest
        } else {
            opt.max_arrival_days * 1440 + 1439
        }
        .min(opt.max_arrival_days * 1440 + 1439);
        if label.arr > latest {
            return false;
        }
    }
    true
}

pub(super) fn assemble(
    data: &Timetable,
    store: &LabelStore,
    rounds: &[Vec<Vec<LabelId>>],
    to: &[usize],
    opt: &SearchOptions,
) -> super::SearchResult {
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let mut destinations = Vec::new();
    for &station in to {
        for candidate in
            super::destination_stations(data, station, opt.include_same_city_at_destination)
        {
            if !destinations.contains(&candidate) {
                destinations.push(candidate);
            }
        }
    }
    for round in rounds.iter() {
        for &destination in &destinations {
            for &label_id in &round[destination] {
                let Some(journey) = build_journey(data, store, label_id) else {
                    continue;
                };
                if opt.include_same_city_at_destination
                    && matches!(journey.sequence.last(), Some(SequenceItem::City(_)))
                {
                    continue;
                }
                if !pass_filter(&journey, opt) {
                    continue;
                }
                if !pass_must_pass_stations(&journey, &opt.must_pass_stations) {
                    continue;
                }
                let signature = journey.signature();
                if seen.insert(signature) {
                    found.push(journey);
                }
            }
        }
    }
    found.sort_by(|a, b| {
        a.duration()
            .cmp(&b.duration())
            .then_with(|| a.transfer_count().cmp(&b.transfer_count()))
            .then_with(|| b.first_dep.cmp(&a.first_dep))
    });
    found.truncate(opt.top_k);
    super::SearchResult {
        journeys: found,
        stats: format!("候选 {} 条", seen.len()),
    }
}

fn build_journey(data: &Timetable, store: &LabelStore, last: LabelId) -> Option<Journey> {
    let mut chain = Vec::new();
    let mut current = Some(last);
    let mut guard = 0;
    while let Some(label_id) = current {
        if guard >= 64 {
            break;
        }
        chain.push(label_id);
        current = store.get(label_id).pred();
        guard += 1;
    }
    chain.reverse();

    let mut legs = Vec::new();
    let mut city_legs = Vec::new();
    let mut sequence = Vec::new();
    let mut first_dep = -1;
    for &label_id in &chain {
        let label = store.get(label_id);
        if let Some(train_id) = label.train_id() {
            let train = &data.trains[train_id];
            let dep_abs = train.stops[label.board_idx as usize].dep + label.day_offset;
            if first_dep < 0 {
                first_dep = dep_abs;
            }
            let leg = Leg {
                train_id,
                code: train.code.clone(),
                from_station: train.stops[label.board_idx as usize].station,
                to_station: train.stops[label.alight_idx as usize].station,
                dep_abs,
                arr_abs: label.arr,
                service_date: train.service_date.clone(),
            };
            sequence.push(SequenceItem::Leg(leg.clone()));
            legs.push(leg);
        } else if let (Some(from_station), Some(to_station)) = (label.city_from(), label.city_to())
        {
            let city = CityLeg {
                from_station,
                to_station,
                start_abs: match label.pred() {
                    Some(pred) => store.get(pred).arr,
                    None => label.arr - label.city_minutes,
                },
                end_abs: label.arr,
                minutes: label.city_minutes,
                source: label.city_source().unwrap_or(CityLinkSource::Local),
            };
            sequence.push(SequenceItem::City(city.clone()));
            city_legs.push(city);
        }
    }
    if first_dep < 0 {
        return None;
    }
    let mut journey = Journey {
        legs,
        city_legs,
        sequence,
        first_dep,
        arrival: store.get(last).arr,
        high_speed_legs: store.get(last).high_speed_legs as usize,
    };
    journey.anchor_city_legs();
    Some(journey)
}

fn better_pick(
    store: &LabelStore,
    current: Option<LabelId>,
    candidate: LabelId,
) -> Option<LabelId> {
    match current {
        None => Some(candidate),
        Some(current) => {
            let candidate_label = store.get(candidate);
            let current_label = store.get(current);
            if candidate_label.first_dep > current_label.first_dep {
                Some(candidate)
            } else {
                Some(current)
            }
        }
    }
}

fn is_better_label(store: &LabelStore, candidate: LabelId, current: LabelId) -> bool {
    let candidate_label = store.get(candidate);
    let current_label = store.get(current);
    candidate_label.first_dep > current_label.first_dep
}

fn chain_has_station(store: &LabelStore, mut label_id: LabelId, station: usize) -> bool {
    let mut guard = 0;
    while guard < 48 {
        let label = store.get(label_id);
        if label.to_station() == Some(station) {
            return true;
        }
        let Some(pred) = label.pred() else {
            break;
        };
        label_id = pred;
        guard += 1;
    }
    false
}

fn chain_uses_train(
    store: &LabelStore,
    mut label_id: LabelId,
    group_id: usize,
    data: &Timetable,
) -> bool {
    let mut guard = 0;
    while guard < 48 {
        let label = store.get(label_id);
        if let Some(train_id) = label.train_id()
            && data.trains[train_id].group_id == group_id
        {
            return true;
        }
        let Some(pred) = label.pred() else {
            break;
        };
        label_id = pred;
        guard += 1;
    }
    false
}

fn ceil_day_offset(minutes: i32) -> i32 {
    if minutes <= 0 {
        0
    } else {
        (minutes + 1439) / 1440
    }
}

fn city_source_code(source: CityLinkSource) -> u8 {
    match source {
        CityLinkSource::Local => 1,
        CityLinkSource::LocalPublic => 2,
        CityLinkSource::Official => 3,
        CityLinkSource::Auto => 4,
    }
}
