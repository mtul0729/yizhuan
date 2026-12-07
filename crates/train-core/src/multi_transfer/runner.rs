use super::*;

pub(super) struct Runner<'a> {
    pub(super) data: &'a Timetable,
    pub(super) index: &'a StationIndex,
    pub(super) opt: &'a MultiOptions,
    pub(super) bans: Vec<TailBanRule>,
    pub(super) dist: Vec<i32>,
    pub(super) states: Vec<MultiState>,
    pub(super) solutions: Vec<usize>,
    pub(super) expanded: usize,
    pub(super) stopped_by_states: bool,
    pub(super) stopped_by_time: bool,
    pub(super) deadline: Instant,
}

impl Runner<'_> {
    pub(super) fn state_limit(&self) -> usize {
        if self.opt.max_expanded_states > 0 {
            self.opt.max_expanded_states
        } else {
            usize::MAX
        }
    }

    pub(super) fn collect(&mut self, states: &[usize], destinations: &HashSet<usize>) -> usize {
        let limited = has_arrival_limit(self.opt);
        let mut reached = 0;
        for &index in states {
            let state = &self.states[index];
            if !destinations.contains(&state.station) {
                continue;
            }
            // 目的城市按“到达任一车站”判断，不再补一段入城接驳。
            if self.opt.include_same_city_at_destination && state.city_to.is_some() {
                continue;
            }
            if state.trips.saturating_sub(1) < self.opt.min_transfers {
                continue;
            }
            if state.first_dep < 0 {
                continue;
            }
            if state.time - state.first_dep > self.opt.max_total_minutes {
                continue;
            }
            if limited && !pass_arrival_at(state.time, state.first_dep, self.opt) {
                continue;
            }
            self.solutions.push(index);
            reached = reached.max(state.trips.saturating_sub(1));
        }
        reached
    }

    pub(super) fn expand(&mut self, beam: &[usize]) -> Vec<usize> {
        let mut all = Vec::new();
        for (position, &index) in beam.iter().enumerate() {
            if self.expanded >= self.state_limit() {
                self.stopped_by_states = true;
                break;
            }
            if position % 128 == 0 && Instant::now() > self.deadline {
                self.stopped_by_time = true;
                break;
            }
            self.expand_one(index, &mut all);
        }
        all
    }

    fn expand_one(&mut self, state_index: usize, sink: &mut Vec<usize>) {
        let state = self.states[state_index].clone();
        let station = state.station;
        let limited = has_arrival_limit(self.opt);
        // 限定换乘站：首次上车不受限，之后每次上车都必须落在允许的换乘站。
        if state.trips > 0
            && self.opt.restrict_transfers
            && !self.opt.transfer_stations.is_empty()
            && !self.opt.transfer_stations.contains(&station)
        {
            return;
        }
        let Some(trains) = self.index.train.get(station) else {
            return;
        };
        let stops = &self.index.stop[station];
        let times = &self.index.time[station];
        let ready = state.time
            + if state.trips == 0 {
                0
            } else {
                self.opt.min_transfer_minutes
            };
        let from = lower_bound(times, ready);
        let wait_limit = ready
            + if state.trips == 0 {
                self.opt.max_wait_minutes.max(self.opt.max_total_minutes)
            } else {
                self.opt.max_wait_minutes
            };

        let mut tried = 0;
        for k in from..times.len() {
            let dep0 = times[k];
            if dep0 > wait_limit {
                break;
            }
            // 首段必须落在出发窗内；索引按出发钟点升序，越界即可整体停止。
            if state.trips == 0 && dep0 > self.opt.depart_latest {
                break;
            }
            let train_id = trains[k];
            let train = &self.data.trains[train_id];
            if !type_allowed(train.type_char, &self.opt.allowed_types)
                || is_banned(train, &self.bans, &self.opt.banned_schedules)
                || !pass_bed_rule_fields(
                    &train.code,
                    self.opt.bed_rules.as_ref(),
                    self.opt.exclude_no_hard_seat,
                    self.opt.exclude_all_soft_sleeper,
                )
            {
                continue;
            }

            if self.data.windowed && ready > dep0 {
                continue;
            }
            let day_k = if ready <= dep0 {
                0
            } else {
                (ready - dep0 + 1439) / 1440
            };
            let dep = dep0 + day_k * 1440;
            if dep > wait_limit {
                continue;
            }

            let board_idx = stops[k];
            let first = state.first_dep >= 0;
            let first_dep = if first { state.first_dep } else { dep };
            let mut alights = 0;
            for alight_idx in (board_idx + 1)..train.stops.len() {
                if alights >= self.opt.max_alight_stops {
                    break;
                }
                let arr = train.stops[alight_idx].arr + day_k * 1440;
                if arr.div_euclid(1440) > self.opt.max_arrival_days {
                    break;
                }
                if arr <= state.time {
                    continue;
                }
                if limited && arrival_blocked(arr, first_dep, self.opt) {
                    break;
                }
                let total = arr - first_dep;
                if total > self.opt.max_total_minutes {
                    break;
                }
                alights += 1;

                let sid = train.stops[alight_idx].station;
                // 与普通模式一致：不回到链条上已有的站。
                if state.board_station == Some(sid) || self.chain_has_station(state_index, sid) {
                    continue;
                }
                let next = MultiState {
                    station: sid,
                    time: arr,
                    trips: state.trips + 1,
                    first_dep,
                    parent: Some(state_index),
                    train_id: Some(train_id),
                    board_idx,
                    alight_idx,
                    board_station: Some(station),
                    dep_abs: dep,
                    city_from: None,
                    city_to: None,
                    city_minutes: 0,
                    city_source: None,
                };
                let next_index = self.states.len();
                self.states.push(next);
                sink.push(next_index);
                self.expanded += 1;
            }
            tried += 1;
            if tried > MAX_EXPANDED_RETRIES {
                break;
            }
        }
    }

    /// 同城接驳：不增加乘车段数，只推进时刻与位置。只返回新增状态。
    pub(super) fn with_city(&mut self, states: &[usize]) -> Vec<usize> {
        let mut out = Vec::new();
        for &index in states {
            if self.stopped_by_states {
                break;
            }
            let state = self.states[index].clone();
            if if state.trips == 0 {
                !self.opt.include_same_city_at_start
            } else {
                !self.opt.allow_same_city_transfer
            } {
                continue;
            }
            let Some(station) = self.data.stations.get(state.station) else {
                continue;
            };
            if station.links.is_empty() {
                continue;
            }
            let links = station.links.clone();
            for link in links {
                if self.expanded >= self.state_limit() {
                    self.stopped_by_states = true;
                    break;
                }
                if link.to == state.station || self.chain_has_station(index, link.to) {
                    continue;
                }
                let time = state.time
                    + link.minutes
                    + if state.trips == 0 {
                        0
                    } else {
                        self.opt.min_transfer_minutes
                    };
                let next = MultiState::city(
                    link.to,
                    time,
                    state.trips,
                    state.first_dep,
                    index,
                    state.station,
                    &link,
                );
                let next_index = self.states.len();
                self.states.push(next);
                out.push(next_index);
                self.expanded += 1;
            }
        }
        out
    }

    fn chain_has_station(&self, mut index: usize, station: usize) -> bool {
        let mut guard = 0;
        loop {
            if guard >= 64 {
                return false;
            }
            let state = &self.states[index];
            if state.station == station {
                return true;
            }
            match state.parent {
                Some(parent) => index = parent,
                None => return false,
            }
            guard += 1;
        }
    }

    pub(super) fn prune(&self, next: &[usize]) -> Vec<usize> {
        let mut ordered = next.to_vec();
        ordered.sort_by(|&a, &b| {
            self.score(a)
                .cmp(&self.score(b))
                .then_with(|| self.states[a].time.cmp(&self.states[b].time))
                .then_with(|| self.states[b].trips.cmp(&self.states[a].trips))
        });
        let mut keep = Vec::new();
        let mut kept = HashSet::new();
        let mut seen_at = HashSet::new();
        let mut per_station: HashMap<usize, usize> = HashMap::new();
        let per_station_cap = (self.opt.beam_width / 60).max(8);
        let mut take = |state_index: usize, keep: &mut Vec<usize>| -> bool {
            let state = &self.states[state_index];
            let key = (state.station, state.time);
            if seen_at.contains(&key) || kept.contains(&state_index) {
                return false;
            }
            let count = per_station.get(&state.station).copied().unwrap_or(0);
            if count >= per_station_cap {
                return false;
            }
            seen_at.insert(key);
            kept.insert(state_index);
            per_station.insert(state.station, count + 1);
            keep.push(state_index);
            keep.len() >= self.opt.beam_width
        };

        // 近距离保留：长途路线在束里常被“已经快到终点”的状态挤掉。
        if self.opt.allow_overnight_transfer && !self.dist.is_empty() {
            // 与基准一致：按状态出现顺序保留每站首个状态，再按距离稳定排序。
            let mut best_by_station = Vec::new();
            let mut seen_station = HashSet::new();
            for &index in &ordered {
                if seen_station.insert(self.states[index].station) {
                    best_by_station.push(index);
                }
            }
            let mut near: Vec<usize> = best_by_station
                .into_iter()
                .filter(|&index| {
                    self.dist
                        .get(self.states[index].station)
                        .is_some_and(|&km| km >= 0)
                })
                .collect();
            near.sort_by_key(|&index| self.dist[self.states[index].station]);
            let reserve = self.opt.beam_width / 2;
            for index in near {
                if keep.len() >= reserve {
                    break;
                }
                take(index, &mut keep);
            }
        }
        for &index in &ordered {
            if take(index, &mut keep) {
                break;
            }
        }
        keep
    }

    fn score(&self, index: usize) -> i32 {
        let state = &self.states[index];
        let Some(&km) = self.dist.get(state.station) else {
            return state.time;
        };
        if km < 0 {
            return state.time + 600;
        }
        state.time + (km as f64 * 0.4).floor() as i32
    }

    pub(super) fn build_journeys(&self, solutions: &[usize]) -> Vec<Journey> {
        let mut ordered = solutions.to_vec();
        ordered.sort_by(|&a, &b| {
            let state_a = &self.states[a];
            let state_b = &self.states[b];
            state_b.trips.cmp(&state_a.trips).then_with(|| {
                (state_a.time - state_a.first_dep).cmp(&(state_b.time - state_b.first_dep))
            })
        });
        let mut list = Vec::new();
        let mut seen = HashSet::new();
        for index in ordered {
            let Some(journey) = self.make_journey(index) else {
                continue;
            };
            if journey.legs.is_empty() {
                continue;
            }
            if journey.transfer_count() < self.opt.min_transfers {
                continue;
            }
            if journey.duration() > self.opt.max_total_minutes {
                continue;
            }
            if !pass_journey_constraints(&journey, self.opt) {
                continue;
            }
            let signature = journey.signature();
            if !seen.insert(signature) {
                continue;
            }
            list.push(journey);
            if list.len() >= self.opt.top_k {
                break;
            }
        }
        list
    }

    fn make_journey(&self, last: usize) -> Option<Journey> {
        let mut chain = Vec::new();
        let mut current = Some(last);
        let mut guard = 0;
        while let Some(index) = current {
            if guard >= 64 {
                break;
            }
            let state = &self.states[index];
            if state.train_id.is_none() && state.city_from.is_none() {
                break;
            }
            chain.push(index);
            current = state.parent;
            guard += 1;
        }
        chain.reverse();
        if chain.is_empty() {
            return None;
        }

        let mut legs: Vec<Leg> = Vec::new();
        let mut city_legs: Vec<CityLeg> = Vec::new();
        let mut sequence: Vec<SequenceItem> = Vec::new();
        for &index in &chain {
            let state = &self.states[index];
            if let Some(train_id) = state.train_id {
                let train = &self.data.trains[train_id];
                let merge = matches!(
                    sequence.last(),
                    Some(SequenceItem::Leg(tail))
                        if tail.train_id == train_id && state.dep_abs >= tail.arr_abs
                );
                if merge {
                    let to_station = train.stops[state.alight_idx].station;
                    if let Some(SequenceItem::Leg(tail)) = sequence.last_mut() {
                        tail.to_station = to_station;
                        tail.arr_abs = state.time;
                    }
                    if let Some(tail) = legs.last_mut() {
                        tail.to_station = to_station;
                        tail.arr_abs = state.time;
                    }
                    continue;
                }
                let leg = Leg {
                    train_id,
                    code: train.code.clone(),
                    from_station: train.stops[state.board_idx].station,
                    to_station: train.stops[state.alight_idx].station,
                    dep_abs: state.dep_abs,
                    arr_abs: state.time,
                    service_date: train.service_date.clone(),
                };
                legs.push(leg.clone());
                sequence.push(SequenceItem::Leg(leg));
            } else if let (Some(from_station), Some(to_station)) = (state.city_from, state.city_to)
            {
                let start_abs = match state.parent {
                    Some(parent) => self.states[parent].time,
                    None => state.time - state.city_minutes,
                };
                let city = CityLeg {
                    from_station,
                    to_station,
                    start_abs,
                    end_abs: state.time,
                    minutes: state.city_minutes,
                    source: state.city_source.unwrap_or(CityLinkSource::Local),
                };
                city_legs.push(city.clone());
                sequence.push(SequenceItem::City(city));
            }
        }
        if legs.is_empty() {
            return None;
        }
        let first_dep = legs[0].dep_abs;
        let arrival = legs[legs.len() - 1].arr_abs;
        let high_speed_legs = legs
            .iter()
            .filter(|leg| HIGH_SPEED_TYPES.contains(&self.data.trains[leg.train_id].type_char))
            .count();
        let mut journey = Journey {
            legs,
            city_legs,
            sequence,
            first_dep,
            arrival,
            high_speed_legs,
        };
        journey.anchor_city_legs();
        Some(journey)
    }
}

fn has_arrival_limit(opt: &MultiOptions) -> bool {
    opt.arrive_same_day
        || opt.arrive_next_day
        || opt.arrive_latest < 1439
        || opt.arrive_earliest > 0
}

fn pass_arrival_at(arrival: i32, first_dep: i32, opt: &MultiOptions) -> bool {
    let clock = arrival.rem_euclid(1440);
    if clock < opt.arrive_earliest || clock > opt.arrive_latest {
        return false;
    }
    let offset = arrival.div_euclid(1440) - first_dep.div_euclid(1440);
    if opt.arrive_next_day {
        return offset == 1;
    }
    if opt.arrive_same_day {
        return offset == 0;
    }
    offset <= 1
}

/// 到达窗已不可能满足：到达日超过允许锚点，或已在最后允许日且钟点越过上限。
fn arrival_blocked(arr: i32, first_dep: i32, opt: &MultiOptions) -> bool {
    let offset = arr.div_euclid(1440) - first_dep.div_euclid(1440);
    let max_offset = if opt.arrive_same_day { 0 } else { 1 };
    if offset > max_offset {
        return true;
    }
    if offset != max_offset {
        return false;
    }
    arr.rem_euclid(1440) > opt.arrive_latest
}

fn pass_journey_constraints(journey: &Journey, opt: &MultiOptions) -> bool {
    // 必经站：任一段到站或发站经过即可。
    if !opt.must_pass_stations.is_empty() {
        let mut visited = HashSet::new();
        for item in &journey.sequence {
            visited.insert(item.from_station());
            visited.insert(item.to_station());
        }
        if opt
            .must_pass_stations
            .iter()
            .any(|station| !visited.contains(station))
        {
            return false;
        }
    }
    // 限定换乘站：首次上车不受限；之后上一段下车站或本站至少一个在集合内。
    if opt.restrict_transfers && !opt.transfer_stations.is_empty() {
        let mut previous_alight = None;
        let mut boarded = 0;
        for item in &journey.sequence {
            let SequenceItem::Leg(leg) = item else {
                continue;
            };
            if boarded > 0
                && !previous_alight.is_some_and(|station| opt.transfer_stations.contains(&station))
                && !opt.transfer_stations.contains(&leg.from_station)
            {
                return false;
            }
            boarded += 1;
            previous_alight = Some(leg.to_station);
        }
    }
    for leg in &journey.legs {
        if !pass_bed_rule_fields(
            &leg.code,
            opt.bed_rules.as_ref(),
            opt.exclude_no_hard_seat,
            opt.exclude_all_soft_sleeper,
        ) {
            return false;
        }
    }
    journey.arrival.div_euclid(1440) <= opt.max_arrival_days
}
