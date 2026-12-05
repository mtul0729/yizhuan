//! 无解时的中转枢纽推荐。
//!
//! 不做完整路径搜索：只统计「出发端 → 枢纽」与「枢纽 → 目的端」各自的直达车，
//! 取两端可达站的交集，按两段最快车程之和排序。

use std::collections::{HashMap, HashSet};

use serde::Serialize;

use crate::search::{is_banned, parse_bans, type_allowed};
use crate::text::format_duration;
use crate::types::Timetable;

pub const HUB_RECOMMEND_LIMIT: usize = 40;

/// 枢纽推荐参数；空车型集合表示不限。
#[derive(Debug, Clone, Default)]
pub struct HubRecommendOptions {
    pub allowed_types: HashSet<char>,
    pub banned: Vec<String>,
    /// 出发端是否包含同城站，对应 `SearchOptions.include_same_city_at_start`。
    pub include_same_city_at_origin: bool,
    /// 目的端是否包含同城站，默认包含。
    pub include_same_city_at_destination: Option<bool>,
    pub limit: Option<usize>,
}

/// 中转枢纽推荐项：两端各取一趟直达车。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HubRecommendation {
    pub station_id: usize,
    pub station: String,
    pub prev_minutes: i32,
    pub prev_trains: usize,
    pub next_minutes: i32,
    pub next_trains: usize,
    pub total_minutes: i32,
}

#[derive(Debug, Clone, Copy)]
struct LegStat {
    minutes: i32,
    trains: usize,
}

pub struct HubRecommender<'a> {
    data: &'a Timetable,
}

impl<'a> HubRecommender<'a> {
    pub fn new(data: &'a Timetable) -> Self {
        Self { data }
    }

    pub fn recommend(
        &self,
        from_id: usize,
        to_id: usize,
        options: &HubRecommendOptions,
    ) -> Vec<HubRecommendation> {
        if from_id >= self.data.stations.len()
            || to_id >= self.data.stations.len()
            || from_id == to_id
        {
            return Vec::new();
        }
        let bans = parse_bans(&options.banned);
        let from_family = self.station_offsets(from_id, true);
        let to_family = self.station_offsets(to_id, true);

        let prev = self.collect(
            &self.station_offsets(from_id, options.include_same_city_at_origin),
            &options.allowed_types,
            &bans,
            true,
        );
        let next = self.collect(
            &self.station_offsets(
                to_id,
                options.include_same_city_at_destination.unwrap_or(true),
            ),
            &options.allowed_types,
            &bans,
            false,
        );

        let mut hubs = Vec::new();
        for (&station_id, before) in &prev {
            let Some(after) = next.get(&station_id) else {
                continue;
            };
            if station_id == from_id || station_id == to_id {
                continue;
            }
            if from_family.contains_key(&station_id) || to_family.contains_key(&station_id) {
                continue;
            }
            let Some(station) = self.data.stations.get(station_id) else {
                continue;
            };
            hubs.push(HubRecommendation {
                station_id,
                station: station.name.clone(),
                prev_minutes: before.minutes,
                prev_trains: before.trains,
                next_minutes: after.minutes,
                next_trains: after.trains,
                total_minutes: before.minutes + after.minutes,
            });
        }

        hubs.sort_by(|a, b| {
            a.total_minutes
                .cmp(&b.total_minutes)
                .then_with(|| (b.prev_trains + b.next_trains).cmp(&(a.prev_trains + a.next_trains)))
                .then_with(|| a.station.cmp(&b.station))
        });
        let limit = options.limit.unwrap_or(HUB_RECOMMEND_LIMIT).max(1);
        hubs.truncate(limit);
        hubs
    }

    /// 站点自身加同城站（若启用），值为到目标站的接驳分钟数。
    fn station_offsets(&self, station_id: usize, include_links: bool) -> HashMap<usize, i32> {
        let mut offsets = HashMap::new();
        offsets.insert(station_id, 0);
        if !include_links {
            return offsets;
        }
        let Some(station) = self.data.stations.get(station_id) else {
            return offsets;
        };
        for link in &station.links {
            offsets
                .entry(link.to)
                .and_modify(|minutes| *minutes = (*minutes).min(link.minutes))
                .or_insert(link.minutes);
        }
        offsets
    }

    /// 扫描全部车次，统计端点站到每个下游站（或每个上游站）的最快车程与车次数。
    fn collect(
        &self,
        offsets: &HashMap<usize, i32>,
        allowed: &HashSet<char>,
        bans: &[crate::search::BanRule],
        forward: bool,
    ) -> HashMap<usize, LegStat> {
        let mut stats: HashMap<usize, LegStat> = HashMap::new();
        for train in &self.data.trains {
            if !type_allowed(train.type_char, allowed)
                || is_banned(train, bans, &HashSet::new())
                || train.stops.len() < 2
            {
                continue;
            }

            let mut edge: Option<usize> = None;
            let mut edge_offset = 0;
            if forward {
                let mut best = i32::MAX;
                for (index, stop) in train.stops.iter().enumerate() {
                    let Some(&offset) = offsets.get(&stop.station) else {
                        continue;
                    };
                    let ready = stop.dep + offset;
                    if ready < best {
                        best = ready;
                        edge = Some(index);
                        edge_offset = offset;
                    }
                }
            } else {
                let mut best = i32::MIN;
                for (index, stop) in train.stops.iter().enumerate() {
                    let Some(&offset) = offsets.get(&stop.station) else {
                        continue;
                    };
                    let arrive = stop.arr + offset;
                    if arrive > best {
                        best = arrive;
                        edge = Some(index);
                        edge_offset = offset;
                    }
                }
            }
            let Some(edge) = edge else {
                continue;
            };

            let edge_station = train.stops[edge].station;
            let mut seen = HashSet::new();
            let mut add = |hub: usize, minutes: i32| {
                if hub == edge_station || offsets.contains_key(&hub) || !seen.insert(hub) {
                    return;
                }
                stats
                    .entry(hub)
                    .and_modify(|stat| {
                        stat.trains += 1;
                        stat.minutes = stat.minutes.min(minutes);
                    })
                    .or_insert(LegStat { minutes, trains: 1 });
            };

            if forward {
                let start = train.stops[edge].dep;
                for stop in &train.stops[edge + 1..] {
                    add(stop.station, minutes_between(start, stop.arr) + edge_offset);
                }
            } else {
                let end = train.stops[edge].arr;
                for stop in &train.stops[..edge] {
                    add(stop.station, minutes_between(stop.dep, end) + edge_offset);
                }
            }
        }
        stats
    }
}

fn minutes_between(start: i32, end: i32) -> i32 {
    let mut minutes = end - start;
    while minutes < 0 {
        minutes += 1440;
    }
    minutes
}

/// 结果文本适配器；CLI 与 Web 共用同一口径。
pub fn hub_recommendation_text(hubs: &[HubRecommendation], limit: usize) -> String {
    if hubs.is_empty() {
        return String::new();
    }
    let limit = limit.clamp(1, hubs.len());
    let mut lines = vec!["可考虑的中转枢纽（仅统计两端直达车次，按车程排序）：".to_string()];
    for (index, hub) in hubs.iter().take(limit).enumerate() {
        lines.push(format!(
            "{}）{}  前段 {} / {} 趟，后段 {} / {} 趟，合计约 {}",
            index + 1,
            hub.station,
            format_duration(hub.prev_minutes),
            hub.prev_trains,
            format_duration(hub.next_minutes),
            hub.next_trains,
            format_duration(hub.total_minutes)
        ));
    }
    lines.join("\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Train;

    fn data() -> Timetable {
        let mut data = Timetable::default();
        for name in ["甲", "乙", "丙", "丁", "戊"] {
            data.new_station(name);
        }
        let ids: std::collections::HashMap<&str, usize> = ["甲", "乙", "丙", "丁", "戊"]
            .into_iter()
            .map(|name| (name, data.find_station(name).unwrap()))
            .collect();
        let mut train = |code: &str, stops: &[(&str, i32, i32)]| {
            let type_char = code.chars().next().unwrap();
            data.trains.push(Train {
                code: code.to_string(),
                type_char,
                stops: stops
                    .iter()
                    .map(|(name, arr, dep)| crate::types::Stop {
                        station: ids[name],
                        arr: *arr,
                        dep: *dep,
                    })
                    .collect(),
                number_value: 0,
                tail: String::new(),
                service_date: String::new(),
                schedule_key: String::new(),
                train_no: String::new(),
                cancelled: false,
                group_id: 0,
            });
        };
        // 甲 → 丙 → 乙（经丙）；甲 → 丁 → 乙；丙和丁都是候选枢纽。
        train("G1", &[("甲", 0, 480), ("丙", 540, 545), ("乙", 600, 605)]);
        train("G2", &[("甲", 0, 500), ("丁", 560, 565), ("乙", 620, 625)]);
        train("G3", &[("甲", 0, 700), ("丙", 760, 765), ("乙", 820, 825)]);
        data
    }

    #[test]
    fn recommends_two_sided_hubs_sorted_by_total_minutes() {
        let data = data();
        let hubs = HubRecommender::new(&data).recommend(
            data.find_station("甲").unwrap(),
            data.find_station("乙").unwrap(),
            &HubRecommendOptions {
                limit: Some(10),
                ..HubRecommendOptions::default()
            },
        );
        assert_eq!(hubs.len(), 2);
        assert_eq!(hubs[0].station, "丙");
        assert_eq!(hubs[0].prev_trains, 2);
        assert_eq!(hubs[1].station, "丁");
        assert_eq!(
            hubs[0].total_minutes,
            hubs[0].prev_minutes + hubs[0].next_minutes
        );
    }

    #[test]
    fn excludes_endpoints_and_respects_limit() {
        let data = data();
        let hubs = HubRecommender::new(&data).recommend(
            data.find_station("甲").unwrap(),
            data.find_station("乙").unwrap(),
            &HubRecommendOptions {
                limit: Some(1),
                ..HubRecommendOptions::default()
            },
        );
        assert_eq!(hubs.len(), 1);
        assert_ne!(hubs[0].station, "甲");
        assert_ne!(hubs[0].station, "乙");
    }

    #[test]
    fn invalid_endpoints_return_empty() {
        let data = data();
        let recommend = HubRecommender::new(&data);
        assert!(
            recommend
                .recommend(99, 0, &HubRecommendOptions::default())
                .is_empty()
        );
        assert!(
            recommend
                .recommend(0, 0, &HubRecommendOptions::default())
                .is_empty()
        );
    }
}
