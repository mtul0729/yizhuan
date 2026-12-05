//! 三种搜索模式共用的行程出口约束。
//!
//! 移植自 TypeScript `packages/core/src/types.ts` 的
//! `passDepartureLimit` / `passArrivalLimit` / `passJourneyConstraints`。
//! 普通、多换乘与拆段搜索都在统一出口再校验一次，避免各模式绕过用户设置。

use std::collections::HashSet;

use crate::search::SearchOptions;
use crate::seat_rules::SeatRules;
use crate::types::{Journey, SequenceItem};

/// 是否启用了到达上限筛选（含当天 / 次日勾选）。
pub fn has_arrival_limit(opt: &SearchOptions) -> bool {
    opt.arrive_same_day
        || opt.arrive_next_day
        || opt.arrive_latest < 1439
        || opt.arrive_earliest > 0
}

/// 出发时间窗：按首段出发钟点比较。
pub fn pass_departure(first_dep: i32, opt: &SearchOptions) -> bool {
    let clock = first_dep.rem_euclid(1440);
    clock >= opt.depart_earliest && clock <= opt.depart_latest
}

/// 到达上限：未勾选日期锚点时允许当天或次日；勾选后只匹配对应日期。
pub fn pass_arrival(arrival: i32, first_dep: i32, opt: &SearchOptions) -> bool {
    if !has_arrival_limit(opt) {
        return true;
    }
    let clock = arrival.rem_euclid(1440);
    if clock < opt.arrive_earliest || clock > opt.arrive_latest {
        return false;
    }
    let offset = arrival.div_euclid(1440) - first_dep.div_euclid(1440);
    if opt.arrive_next_day {
        offset == 1
    } else if opt.arrive_same_day {
        offset == 0
    } else {
        offset <= 1
    }
}

/// 必经站：任一段到站或发站经过即可。
pub fn pass_must_pass_stations(journey: &Journey, must_pass: &[usize]) -> bool {
    if must_pass.is_empty() {
        return true;
    }
    let mut visited: HashSet<usize> = HashSet::new();
    for item in &journey.sequence {
        visited.insert(item.from_station());
        visited.insert(item.to_station());
    }
    must_pass.iter().all(|station| visited.contains(station))
}

/// 限定换乘站：首次上车不受限；之后上一段下车站或本站至少一个在集合内。
pub fn pass_transfer_stations(journey: &Journey, opt: &SearchOptions) -> bool {
    pass_transfer_stations_fields(journey, opt.restrict_transfers, &opt.transfer_stations)
}

/// 限定换乘站的字段级实现，供参数结构不同的拆段搜索复用。
pub fn pass_transfer_stations_fields(
    journey: &Journey,
    restrict_transfers: bool,
    transfer_stations: &HashSet<usize>,
) -> bool {
    if !restrict_transfers || transfer_stations.is_empty() {
        return true;
    }
    let mut previous_alight = None;
    let mut boarded = 0usize;
    for item in &journey.sequence {
        let SequenceItem::Leg(leg) = item else {
            continue;
        };
        if boarded > 0
            && !previous_alight.is_some_and(|station| transfer_stations.contains(&station))
            && !transfer_stations.contains(&leg.from_station)
        {
            return false;
        }
        boarded += 1;
        previous_alight = Some(leg.to_station);
    }
    true
}

/// 卧铺规则：逐段检查车次。
pub fn pass_bed_rules(journey: &Journey, opt: &SearchOptions) -> bool {
    pass_bed_rules_fields(
        journey,
        opt.bed_rules.as_ref(),
        opt.exclude_no_hard_seat,
        opt.exclude_all_soft_sleeper,
    )
}

/// 卧铺规则的字段级实现，供参数结构不同的拆段搜索复用。
pub fn pass_bed_rules_fields(
    journey: &Journey,
    rules: Option<&SeatRules>,
    exclude_no_hard_seat: bool,
    exclude_all_soft_sleeper: bool,
) -> bool {
    let Some(rules) = rules else {
        return true;
    };
    journey.legs.iter().all(|leg| {
        !(exclude_no_hard_seat && rules.is_all_sleeper(&leg.code))
            && !(exclude_all_soft_sleeper && rules.is_soft_only(&leg.code))
    })
}

/// 到达日上限：与普通搜索一致，按绝对到达日索引比较。
pub fn pass_max_arrival_days(journey: &Journey, opt: &SearchOptions) -> bool {
    journey.arrival.div_euclid(1440) <= opt.max_arrival_days
}

/// 多换乘 / 拆段共用的出口约束。时间窗与换乘次数仍由各入口单独处理。
pub fn pass_journey_constraints(journey: &Journey, opt: &SearchOptions) -> bool {
    pass_must_pass_stations(journey, &opt.must_pass_stations)
        && pass_transfer_stations(journey, opt)
        && pass_bed_rules(journey, opt)
        && pass_max_arrival_days(journey, opt)
}

/// 普通搜索入口过滤：出发窗、到达窗与到达日上限。
pub fn pass_filter(journey: &Journey, opt: &SearchOptions) -> bool {
    pass_departure(journey.first_dep, opt)
        && pass_arrival(journey.arrival, journey.first_dep, opt)
        && pass_max_arrival_days(journey, opt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::SearchOptions;
    use crate::types::{Leg, SequenceItem};

    fn journey(first_dep: i32, arrival: i32) -> Journey {
        let leg = Leg {
            train_id: 0,
            code: "G1".to_string(),
            from_station: 0,
            to_station: 1,
            dep_abs: first_dep,
            arr_abs: arrival,
            service_date: "2026-12-01".to_string(),
        };
        Journey {
            legs: vec![leg.clone()],
            city_legs: Vec::new(),
            sequence: vec![SequenceItem::Leg(leg)],
            first_dep,
            arrival,
            high_speed_legs: 1,
        }
    }

    #[test]
    fn arrival_window_respects_next_day_flag() {
        let opt = SearchOptions {
            arrive_latest: 2 * 60,
            arrive_next_day: true,
            ..SearchOptions::default()
        };
        assert!(pass_arrival(26 * 60, 20 * 60, &opt));
        assert!(!pass_arrival(2 * 60, 20 * 60, &opt));

        let opt = SearchOptions {
            arrive_latest: 2 * 60,
            ..SearchOptions::default()
        };
        assert!(pass_arrival(26 * 60, 20 * 60, &opt));
        assert!(!pass_arrival(3 * 60, 20 * 60, &opt));
    }

    #[test]
    fn arrival_window_respects_same_day_flag() {
        let opt = SearchOptions {
            arrive_latest: 12 * 60,
            arrive_same_day: true,
            ..SearchOptions::default()
        };
        assert!(pass_arrival(11 * 60, 8 * 60, &opt));
        assert!(!pass_arrival(26 * 60, 20 * 60, &opt));

        let opt = SearchOptions {
            arrive_same_day: true,
            ..SearchOptions::default()
        };
        assert!(pass_arrival(23 * 60, 8 * 60, &opt));
        assert!(!pass_arrival(25 * 60, 20 * 60, &opt));
    }

    #[test]
    fn journey_constraints_cover_must_pass_and_max_days() {
        let mut j = journey(8 * 60, 12 * 60);
        let opt = SearchOptions {
            must_pass_stations: vec![1],
            max_arrival_days: 0,
            ..SearchOptions::default()
        };
        assert!(pass_journey_constraints(&j, &opt));

        j.arrival = 24 * 60 + 60;
        assert!(!pass_journey_constraints(&j, &opt));
        let opt = SearchOptions {
            must_pass_stations: vec![9],
            ..SearchOptions::default()
        };
        assert!(!pass_journey_constraints(&j, &opt));
    }
}
