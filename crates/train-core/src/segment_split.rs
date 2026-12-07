//! 拆段替换：先求基础方案，再把高铁 / 动车段替换成同区间的多段方案。
//!
//! 移植自 TypeScript `packages/core/src/segmentSplit.ts`。替换段允许比原段
//! 晚到，但整条行程最多比基础方案晚 `late_minutes` 分钟；搜索仍在纯核心内
//! 完成，不接触文件、网络或数据库。

use std::collections::HashSet;

use crate::journey_filter::{
    pass_bed_rules_fields, pass_must_pass_stations, pass_transfer_stations_fields,
};
use crate::search::{SearchOptions, search_with_stats};
use crate::seat_rules::SeatRules;
use crate::types::{Journey, Leg, SequenceItem, Timetable};

/// 拆段替换参数；默认值与 TypeScript `SplitOptions` 一致。
#[derive(Debug, Clone)]
pub struct SplitOptions {
    pub max_transfers: usize,
    pub min_transfer_minutes: i32,
    pub late_minutes: i32,
    pub base_count: usize,
    pub replace_per_leg: usize,
    pub sub_max_transfers: usize,
    pub top_k: usize,
    pub depart_earliest: i32,
    pub depart_latest: i32,
    pub max_arrival_days: i32,
    pub allowed_types: HashSet<char>,
    pub banned: Vec<String>,
    pub banned_schedules: HashSet<String>,
    pub restrict_transfers: bool,
    pub transfer_stations: HashSet<usize>,
    pub must_pass_stations: Vec<usize>,
    pub bed_rules: Option<SeatRules>,
    pub exclude_no_hard_seat: bool,
    pub exclude_all_soft_sleeper: bool,
    /// 基础搜索是否接受目的城市任一车站；替换子段不展开。
    pub include_same_city_at_destination: bool,
    /// 普通搜索每站标签上限；对应 TypeScript 的 `PlanProfile.maxLabels`。
    pub max_labels: usize,
}

impl Default for SplitOptions {
    fn default() -> Self {
        Self {
            max_transfers: 3,
            min_transfer_minutes: 8,
            late_minutes: 120,
            base_count: 3,
            replace_per_leg: 6,
            sub_max_transfers: 3,
            top_k: 20,
            depart_earliest: 0,
            depart_latest: 1439,
            max_arrival_days: 2,
            allowed_types: HashSet::new(),
            banned: Vec::new(),
            banned_schedules: HashSet::new(),
            restrict_transfers: false,
            transfer_stations: HashSet::new(),
            must_pass_stations: Vec::new(),
            bed_rules: None,
            exclude_no_hard_seat: false,
            exclude_all_soft_sleeper: false,
            include_same_city_at_destination: false,
            max_labels: 12,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SplitResult {
    pub journeys: Vec<Journey>,
    pub stats: String,
}

/// 拆段替换搜索。每次查询复用同一份只读时刻表。
pub struct SegmentSplitSearch<'a> {
    data: &'a Timetable,
}

impl<'a> SegmentSplitSearch<'a> {
    pub fn new(data: &'a Timetable) -> Self {
        Self { data }
    }

    pub fn search(&self, from: usize, to: usize, opt: &SplitOptions) -> SplitResult {
        self.search_set(&[from], &[to], opt)
    }

    /// 候选集合搜索：基础方案按起点/终点并集搜索，拆段替换仍按单段处理。
    pub fn search_set(&self, from: &[usize], to: &[usize], opt: &SplitOptions) -> SplitResult {
        let base_opt = self.base_options(opt);
        let base_result = crate::search::search_set_with_stats(self.data, from, to, &base_opt);
        if base_result.journeys.is_empty() {
            return SplitResult {
                journeys: Vec::new(),
                stats: format!("先算最优方案时就没有结果（{}）", base_result.stats),
            };
        }

        let mut results = Vec::new();
        let mut seen = HashSet::new();
        for journey in base_result.journeys.iter().take(opt.base_count) {
            if seen.insert(journey.signature()) {
                results.push(journey.clone());
            }
        }

        let mut replaced = 0usize;
        let base_count = opt.base_count.min(base_result.journeys.len());
        for base_journey in base_result.journeys.iter().take(base_count) {
            for (leg_index, leg) in base_journey.legs.iter().enumerate() {
                if leg.arr_abs - leg.dep_abs < 30 {
                    continue;
                }
                let Some(train) = self.data.trains.get(leg.train_id) else {
                    continue;
                };
                if !is_high_speed(train.type_char) {
                    continue;
                }

                let sub_opt = self.sub_options(leg, opt);
                let sub_result =
                    search_with_stats(self.data, leg.from_station, leg.to_station, &sub_opt);
                let mut take = 0usize;
                for replacement in &sub_result.journeys {
                    if take >= opt.replace_per_leg {
                        break;
                    }
                    if replacement.legs.len() < 2
                        || replacement.arrival > leg.arr_abs + opt.late_minutes
                        || replacement.first_dep < leg.dep_abs
                    {
                        continue;
                    }
                    let Some(merged) = self.splice(base_journey, leg_index, replacement) else {
                        continue;
                    };
                    if merged.duration() > base_journey.duration() + opt.late_minutes {
                        continue;
                    }
                    if !pass_journey_constraints(&merged, opt) {
                        continue;
                    }
                    if !seen.insert(merged.signature()) {
                        continue;
                    }
                    results.push(merged);
                    replaced += 1;
                    take += 1;
                }
            }
        }

        results.sort_by(|left, right| {
            left.duration()
                .cmp(&right.duration())
                .then_with(|| right.transfer_count().cmp(&left.transfer_count()))
        });
        results.truncate(opt.top_k);
        SplitResult {
            journeys: results,
            stats: format!(
                "基础方案 {base_count} 条，{}；拆段替换 {replaced} 条",
                base_result.stats
            ),
        }
    }

    fn base_options(&self, opt: &SplitOptions) -> SearchOptions {
        SearchOptions {
            allowed_types: opt.allowed_types.clone(),
            depart_earliest: opt.depart_earliest,
            depart_latest: opt.depart_latest,
            max_arrival_days: opt.max_arrival_days,
            max_transfers: opt.max_transfers,
            min_transfer_minutes: opt.min_transfer_minutes,
            top_k: opt.base_count.max(3),
            max_labels: opt.max_labels,
            banned: opt.banned.clone(),
            banned_schedules: opt.banned_schedules.clone(),
            allow_same_city_transfer: true,
            include_same_city_at_destination: opt.include_same_city_at_destination,
            restrict_transfers: opt.restrict_transfers,
            transfer_stations: opt.transfer_stations.clone(),
            must_pass_stations: opt.must_pass_stations.clone(),
            bed_rules: opt.bed_rules.clone(),
            exclude_no_hard_seat: opt.exclude_no_hard_seat,
            exclude_all_soft_sleeper: opt.exclude_all_soft_sleeper,
            ..SearchOptions::default()
        }
    }

    fn sub_options(&self, leg: &Leg, opt: &SplitOptions) -> SearchOptions {
        SearchOptions {
            allowed_types: opt.allowed_types.clone(),
            depart_earliest: 0,
            depart_latest: 1439,
            arrive_earliest: 0,
            arrive_latest: 1439,
            max_arrival_days: opt.max_arrival_days,
            max_transfers: opt.sub_max_transfers,
            min_transfer_minutes: opt.min_transfer_minutes,
            // 子搜索按全局时长取 topK，之后才按“不得晚于原段 + late_minutes”
            // 过滤；同日后续服务日会挤掉真正可替换的换乘方案，因此与
            // TypeScript `SPLIT_SUB_TOP_K` 保持一致取 200。
            top_k: opt.replace_per_leg.max(200),
            max_labels: opt.max_labels,
            start_minutes: leg.dep_abs,
            banned: opt.banned.clone(),
            banned_schedules: opt.banned_schedules.clone(),
            allow_same_city_transfer: true,
            restrict_transfers: opt.restrict_transfers,
            transfer_stations: opt.transfer_stations.clone(),
            bed_rules: opt.bed_rules.clone(),
            exclude_no_hard_seat: opt.exclude_no_hard_seat,
            exclude_all_soft_sleeper: opt.exclude_all_soft_sleeper,
            ..SearchOptions::default()
        }
    }

    fn splice(
        &self,
        base_journey: &Journey,
        target_index: usize,
        replacement: &Journey,
    ) -> Option<Journey> {
        let target = base_journey.legs.get(target_index)?;
        let sequence_index = base_journey
            .sequence
            .iter()
            .position(|item| matches!(item, SequenceItem::Leg(leg) if leg == target))?;

        let mut sequence = Vec::new();
        sequence.extend_from_slice(&base_journey.sequence[..sequence_index]);
        sequence.extend(replacement.sequence.iter().cloned());
        sequence.extend_from_slice(&base_journey.sequence[sequence_index + 1..]);

        let mut journey = Journey {
            legs: Vec::new(),
            city_legs: Vec::new(),
            sequence,
            first_dep: -1,
            arrival: -1,
            high_speed_legs: 0,
        };
        for item in &journey.sequence {
            match item {
                SequenceItem::Leg(leg) => {
                    journey.legs.push(leg.clone());
                    if journey.first_dep < 0 {
                        journey.first_dep = leg.dep_abs;
                    }
                    journey.arrival = leg.arr_abs;
                }
                SequenceItem::City(leg) => {
                    journey.city_legs.push(leg.clone());
                    journey.arrival = leg.end_abs;
                }
            }
        }
        if journey.first_dep < 0 {
            return None;
        }
        journey.high_speed_legs = journey
            .legs
            .iter()
            .filter(|leg| {
                self.data
                    .trains
                    .get(leg.train_id)
                    .is_some_and(|train| is_high_speed(train.type_char))
            })
            .count();
        journey.anchor_city_legs();
        Some(journey)
    }
}

pub fn is_high_speed(type_char: char) -> bool {
    matches!(type_char, 'X' | 'G' | 'D' | 'C' | 'S')
}

fn pass_journey_constraints(journey: &Journey, opt: &SplitOptions) -> bool {
    let first_clock = journey.first_dep.rem_euclid(1440);
    (opt.depart_earliest..=opt.depart_latest).contains(&first_clock)
        && pass_must_pass_stations(journey, &opt.must_pass_stations)
        && pass_transfer_stations_fields(journey, opt.restrict_transfers, &opt.transfer_stations)
        && pass_bed_rules_fields(
            journey,
            opt.bed_rules.as_ref(),
            opt.exclude_no_hard_seat,
            opt.exclude_all_soft_sleeper,
        )
        && journey.arrival.div_euclid(1440) <= opt.max_arrival_days
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::resolve_station;

    fn fixture() -> Timetable {
        let mut data = Timetable::default();
        data.parse_text(
            "离线数据版本：20261127\n\
             开行日期：2026/11/26\n\
             \n\
             G1\n\
             甲站\t08:00\t08:00\n\
             丙站\t12:00\t12:00\n\
             \n\
             G2\n\
             甲站\t08:10\t08:10\n\
             乙站\t10:00\t10:02\n\
             \n\
             G3\n\
             乙站\t10:20\t10:20\n\
             丙站\t11:50\t11:50\n\
             \n\
             K4\n\
             甲站\t07:00\t07:00\n\
             乙站\t11:00\t11:02\n\
             丙站\t15:00\t15:00\n",
            "",
            0,
        );
        data.finish_load();
        data
    }

    fn station(data: &Timetable, name: &str) -> usize {
        resolve_station(data, name).unwrap()
    }

    fn run(data: &Timetable, opt: &SplitOptions) -> SplitResult {
        SegmentSplitSearch::new(data).search(station(data, "甲站"), station(data, "丙站"), opt)
    }

    #[test]
    fn replaces_a_high_speed_leg_with_a_faster_transfer_chain() {
        let data = fixture();
        let opt = SplitOptions {
            max_transfers: 0,
            sub_max_transfers: 2,
            ..SplitOptions::default()
        };
        let result = run(&data, &opt);
        assert_eq!(result.stats, "基础方案 1 条，候选 1 条；拆段替换 1 条");
        assert_eq!(result.journeys.len(), 2);
        let split = result
            .journeys
            .iter()
            .find(|journey| journey.legs.len() == 2)
            .expect("应生成两段拆段方案");
        let codes: Vec<&str> = split.legs.iter().map(|leg| leg.code.as_str()).collect();
        assert_eq!(codes, vec!["G2", "G3"]);
        assert_eq!(split.first_dep, 8 * 60 + 10);
        assert_eq!(split.arrival, 11 * 60 + 50);
        assert_eq!(split.high_speed_legs, 2);
    }

    #[test]
    fn replacement_cannot_move_first_departure_outside_the_window() {
        let data = fixture();
        let opt = SplitOptions {
            max_transfers: 0,
            sub_max_transfers: 2,
            depart_earliest: 7 * 60,
            depart_latest: 8 * 60 + 5,
            ..SplitOptions::default()
        };
        let result = run(&data, &opt);
        assert!(result.journeys.iter().all(|journey| {
            (opt.depart_earliest..=opt.depart_latest).contains(&journey.first_dep)
        }));
    }

    #[test]
    fn excludes_all_sleeper_trains_from_base_and_replacements() {
        let mut data = Timetable::default();
        data.parse_text(
            "离线数据版本：20261127\n\
             开行日期：2026/11/26\n\
             \n\
             G1\n\
             甲站\t08:00\t08:00\n\
             丙站\t12:00\t12:00\n\
             \n\
             G2\n\
             甲站\t08:05\t08:05\n\
             乙站\t09:00\t09:00\n\
             \n\
             Z2\n\
             甲站\t08:06\t08:06\n\
             乙站\t09:02\t09:02\n\
             \n\
             G3\n\
             乙站\t09:20\t09:20\n\
             丙站\t11:50\t11:50\n",
            "",
            0,
        );
        data.finish_load();
        let opt = SplitOptions {
            max_transfers: 0,
            sub_max_transfers: 1,
            ..SplitOptions::default()
        };
        assert!(
            run(&data, &opt)
                .journeys
                .iter()
                .any(|journey| journey.legs.iter().any(|leg| leg.code == "Z2"))
        );

        let filtered_opt = SplitOptions {
            bed_rules: Some(SeatRules::from_text("")),
            exclude_no_hard_seat: true,
            ..opt
        };
        let filtered = run(&data, &filtered_opt);
        assert!(!filtered.journeys.is_empty());
        assert!(
            filtered
                .journeys
                .iter()
                .all(|journey| journey.legs.iter().all(|leg| leg.code != "Z2"))
        );
    }

    #[test]
    fn enforces_late_arrival_and_total_duration_limits() {
        let mut data = Timetable::default();
        data.parse_text(
            "离线数据版本：20261127\n\
             开行日期：2026/11/26\n\
             \n\
             G1\n\
             甲站\t08:00\t08:00\n\
             丙站\t12:00\t12:00\n\
             \n\
             G2\n\
             甲站\t08:10\t08:10\n\
             乙站\t10:00\t10:02\n\
             \n\
             G3\n\
             乙站\t10:20\t10:20\n\
             丙站\t12:40\t12:40\n",
            "",
            0,
        );
        data.finish_load();
        let opt = SplitOptions {
            max_transfers: 0,
            sub_max_transfers: 2,
            late_minutes: 0,
            ..SplitOptions::default()
        };
        let result = run(&data, &opt);
        assert_eq!(result.journeys.len(), 1);
        assert_eq!(result.journeys[0].legs[0].code, "G1");
        assert_eq!(result.stats, "基础方案 1 条，候选 1 条；拆段替换 0 条");

        let relaxed = SplitOptions {
            late_minutes: 60,
            ..opt
        };
        let result = run(&data, &relaxed);
        assert_eq!(result.stats, "基础方案 1 条，候选 1 条；拆段替换 1 条");
        assert_eq!(result.journeys.len(), 2);
        let split = result
            .journeys
            .iter()
            .find(|journey| journey.legs.len() == 2)
            .expect("放宽晚到限制后应生成两段拆段方案");
        let codes: Vec<&str> = split.legs.iter().map(|leg| leg.code.as_str()).collect();
        assert_eq!(codes, vec!["G2", "G3"]);
    }

    #[test]
    fn sub_search_does_not_reapply_must_pass_stations() {
        let mut data = Timetable::default();
        data.parse_text(
            "离线数据版本：20261127\n\
             开行日期：2026/11/26\n\
             \n\
             G1\n\
             甲站\t08:00\t08:00\n\
             乙站\t08:40\t08:40\n\
             \n\
             G2\n\
             乙站\t09:00\t09:00\n\
             丙站\t12:00\t12:00\n\
             \n\
             H1\n\
             乙站\t09:10\t09:10\n\
             丁站\t10:30\t10:30\n\
             \n\
             H2\n\
             丁站\t10:45\t10:45\n\
             丙站\t11:50\t11:50\n",
            "",
            0,
        );
        data.finish_load();
        let must_pass = station(&data, "甲站");
        let opt = SplitOptions {
            max_transfers: 1,
            sub_max_transfers: 1,
            must_pass_stations: vec![must_pass],
            ..SplitOptions::default()
        };
        let result = run(&data, &opt);
        assert_eq!(result.stats, "基础方案 1 条，候选 1 条；拆段替换 1 条");
        assert_eq!(result.journeys.len(), 2);
        let split = result
            .journeys
            .iter()
            .find(|journey| journey.legs.len() == 3)
            .expect("子搜索不应重复应用必经站，否则替换链会被错误过滤");
        let codes: Vec<&str> = split.legs.iter().map(|leg| leg.code.as_str()).collect();
        assert_eq!(codes, vec!["G1", "H1", "H2"]);
    }

    #[test]
    fn only_splits_high_speed_legs() {
        let mut data = Timetable::default();
        data.parse_text(
            "离线数据版本：20261127\n\
             开行日期：2026/11/26\n\
             \n\
             K9\n\
             甲站\t06:00\t06:00\n\
             丁站\t09:00\t09:10\n\
             丙站\t16:00\t16:00\n\
             \n\
             G8\n\
             甲站\t06:20\t06:20\n\
             丁站\t08:30\t08:32\n\
             \n\
             G7\n\
             丁站\t08:40\t08:40\n\
             丙站\t10:40\t10:40\n",
            "",
            0,
        );
        data.finish_load();
        let opt = SplitOptions {
            max_transfers: 0,
            sub_max_transfers: 2,
            ..SplitOptions::default()
        };
        let result = SegmentSplitSearch::new(&data).search(
            station(&data, "甲站"),
            station(&data, "丙站"),
            &opt,
        );
        assert_eq!(result.journeys.len(), 1);
        assert_eq!(result.journeys[0].legs[0].code, "K9");
    }
}
