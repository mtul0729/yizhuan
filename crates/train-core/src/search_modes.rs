//! 搜索模式选项映射、紧凑换乘补算与结果文本组装。
//!
//! 移植自 TypeScript `packages/core/src/searchModes.ts`。核心只做纯计算，
//! 时刻表与行程由调用方注入；文本保持与 Web / CLI / 桌面端一致。

use std::collections::{HashMap, HashSet};

use crate::journey_view::{JourneyView, TightTransfer, journey_view_text};
use crate::multi_transfer::MultiOptions;
#[cfg(test)]
use crate::search::search;
use crate::search::{SearchOptions, search_set};
use crate::segment_split::SplitOptions;
use crate::text::format_hm;
use crate::types::{Journey, Timetable};

/// 按端分级的性能档位：只改束宽、预算与标签上限，不改算法。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PerfProfile {
    pub beam_width: usize,
    pub search_seconds: i32,
    pub multi_state_budget: usize,
    pub max_labels: usize,
}

pub const DESKTOP_PROFILE: PerfProfile = PerfProfile {
    beam_width: 4000,
    search_seconds: 30,
    multi_state_budget: 5_000_000,
    max_labels: 12,
};

pub const MOBILE_PROFILE: PerfProfile = PerfProfile {
    beam_width: 1400,
    search_seconds: 12,
    multi_state_budget: 2_000_000,
    max_labels: 10,
};

/// 紧凑换乘补算：记录本次查询额外的紧凑方案及其最小换乘间隙。
#[derive(Debug, Clone, Default)]
pub struct TightTransfers {
    min_transfer_ref: i32,
    slack_used: i32,
    signatures: HashSet<String>,
    gaps: HashMap<String, i32>,
}

impl TightTransfers {
    pub fn new() -> Self {
        Self {
            min_transfer_ref: 15,
            slack_used: 0,
            signatures: HashSet::new(),
            gaps: HashMap::new(),
        }
    }

    pub fn reset(&mut self) {
        self.signatures.clear();
        self.gaps.clear();
    }

    pub fn tight_minutes(opt: &SearchOptions, slack: i32) -> i32 {
        let slack = slack.max(0);
        (opt.min_transfer_minutes - slack).max(1)
    }

    /// 用更短的最小换乘再算一遍，把多出来的紧凑方案并入 `main`。
    pub fn merge_tight(
        &mut self,
        main: &mut Vec<Journey>,
        data: &Timetable,
        from: usize,
        to: usize,
        opt: &SearchOptions,
        slack: i32,
    ) -> bool {
        self.merge_tight_set(main, data, &[from], &[to], opt, slack)
    }

    /// 候选集合版本的紧凑换乘合并。
    pub fn merge_tight_set(
        &mut self,
        main: &mut Vec<Journey>,
        data: &Timetable,
        from: &[usize],
        to: &[usize],
        opt: &SearchOptions,
        slack: i32,
    ) -> bool {
        let tight_min = Self::tight_minutes(opt, slack);
        self.min_transfer_ref = opt.min_transfer_minutes;
        self.slack_used = slack;
        self.reset();
        if tight_min >= opt.min_transfer_minutes {
            return false;
        }

        let alt = SearchOptions {
            max_transfers: opt.max_transfers,
            min_transfer_minutes: tight_min,
            depart_earliest: opt.depart_earliest,
            depart_latest: opt.depart_latest,
            arrive_same_day: opt.arrive_same_day,
            arrive_next_day: opt.arrive_next_day,
            arrive_earliest: opt.arrive_earliest,
            arrive_latest: opt.arrive_latest,
            max_arrival_days: opt.max_arrival_days,
            top_k: (opt.top_k * 2).max(opt.top_k + 8),
            include_same_city_at_start: opt.include_same_city_at_start,
            include_same_city_at_destination: opt.include_same_city_at_destination,
            any_time: opt.any_time,
            restrict_transfers: opt.restrict_transfers,
            allow_same_city_transfer: opt.allow_same_city_transfer,
            bed_rules: opt.bed_rules.clone(),
            exclude_no_hard_seat: opt.exclude_no_hard_seat,
            exclude_all_soft_sleeper: opt.exclude_all_soft_sleeper,
            allowed_types: opt.allowed_types.clone(),
            transfer_stations: opt.transfer_stations.clone(),
            must_pass_stations: opt.must_pass_stations.clone(),
            banned: opt.banned.clone(),
            banned_schedules: opt.banned_schedules.clone(),
            max_labels: opt.max_labels,
            start_minutes: opt.start_minutes,
            high_speed_types: opt.high_speed_types.clone(),
            allow_overnight_transfer: opt.allow_overnight_transfer,
            transfer_note: opt.transfer_note.clone(),
            keep_cancelled: opt.keep_cancelled,
        };

        let extra = search_set(data, from, to, &alt);
        let mut have: HashSet<String> = main.iter().map(Journey::signature).collect();
        let mut added = 0usize;
        for journey in extra {
            let signature = journey.signature();
            if have.contains(&signature) {
                continue;
            }
            let gap = min_transfer_gap(&journey);
            if gap >= opt.min_transfer_minutes {
                continue;
            }
            have.insert(signature.clone());
            self.signatures.insert(signature.clone());
            self.gaps.insert(signature, gap);
            main.push(journey);
            added += 1;
        }
        if added == 0 {
            self.reset();
            return false;
        }
        main.sort_by(|a, b| {
            a.duration()
                .cmp(&b.duration())
                .then_with(|| a.transfer_count().cmp(&b.transfer_count()))
        });
        main.truncate(opt.top_k);
        true
    }

    pub fn tight_transfer(&self, journey: &Journey) -> Option<TightTransfer> {
        let signature = journey.signature();
        if !self.signatures.contains(&signature) {
            return None;
        }
        let gap = *self.gaps.get(&signature)?;
        Some(TightTransfer {
            gap_minutes: gap,
            min_transfer_minutes: self.min_transfer_ref,
            saved_minutes: (self.min_transfer_ref - gap).max(0),
        })
    }

    fn max_slack_text(&self, opt: &SearchOptions) -> i32 {
        self.min_transfer_ref - Self::tight_minutes(opt, self.slack_used)
    }
}

/// 行程内最小换乘间隙；无换乘时返回 9999。
pub fn min_transfer_gap(journey: &Journey) -> i32 {
    let mut min = i32::MAX;
    for window in journey.legs.windows(2) {
        let gap = window[1].dep_abs - window[0].arr_abs;
        if gap < min {
            min = gap;
        }
    }
    if min == i32::MAX { 9999 } else { min }
}

/// 产品选项 → 多换乘选项。
pub fn build_multi_options(opt: &SearchOptions, profile: PerfProfile, slack: i32) -> MultiOptions {
    let max_transfers = opt.max_transfers;
    MultiOptions {
        max_transfers,
        min_transfers: 3.min(max_transfers),
        min_transfer_minutes: TightTransfers::tight_minutes(opt, slack),
        allow_overnight_transfer: opt.allow_overnight_transfer,
        max_total_minutes: if opt.allow_overnight_transfer {
            48 * 60
        } else {
            24 * 60
        },
        max_wait_minutes: if opt.allow_overnight_transfer {
            12 * 60
        } else {
            240
        },
        top_k: opt.top_k.max(1),
        depart_earliest: opt.depart_earliest,
        depart_latest: opt.depart_latest,
        max_arrival_days: opt.max_arrival_days,
        arrive_earliest: opt.arrive_earliest,
        arrive_latest: opt.arrive_latest,
        arrive_same_day: opt.arrive_same_day,
        arrive_next_day: opt.arrive_next_day,
        allow_same_city_transfer: opt.allow_same_city_transfer,
        include_same_city_at_start: opt.include_same_city_at_start,
        include_same_city_at_destination: opt.include_same_city_at_destination,
        restrict_transfers: opt.restrict_transfers,
        transfer_stations: opt.transfer_stations.clone(),
        must_pass_stations: opt.must_pass_stations.clone(),
        bed_rules: opt.bed_rules.clone(),
        exclude_no_hard_seat: opt.exclude_no_hard_seat,
        exclude_all_soft_sleeper: opt.exclude_all_soft_sleeper,
        beam_width: profile.beam_width.max(1),
        max_expanded_states: profile.multi_state_budget,
        search_seconds: profile.search_seconds.max(5),
        allowed_types: opt.allowed_types.clone(),
        banned: opt.banned.clone(),
        banned_schedules: opt.banned_schedules.clone(),
        ..MultiOptions::default()
    }
}

/// 产品选项 → 拆段替换选项。
pub fn build_split_options(opt: &SearchOptions, profile: PerfProfile, slack: i32) -> SplitOptions {
    SplitOptions {
        late_minutes: 120,
        base_count: 3,
        replace_per_leg: 6,
        top_k: opt.top_k.max(1),
        max_transfers: opt.max_transfers,
        sub_max_transfers: opt.max_transfers,
        min_transfer_minutes: TightTransfers::tight_minutes(opt, slack),
        depart_earliest: opt.depart_earliest,
        depart_latest: opt.depart_latest,
        max_arrival_days: opt.max_arrival_days,
        restrict_transfers: opt.restrict_transfers,
        transfer_stations: opt.transfer_stations.clone(),
        must_pass_stations: opt.must_pass_stations.clone(),
        bed_rules: opt.bed_rules.clone(),
        exclude_no_hard_seat: opt.exclude_no_hard_seat,
        exclude_all_soft_sleeper: opt.exclude_all_soft_sleeper,
        include_same_city_at_destination: opt.include_same_city_at_destination,
        allowed_types: opt.allowed_types.clone(),
        banned: opt.banned.clone(),
        banned_schedules: opt.banned_schedules.clone(),
        max_labels: profile.max_labels,
    }
}

/// 多换乘 / 拆段模式的结果标题与列表。
#[allow(clippy::too_many_arguments)]
pub fn format_mode_result(
    title: &str,
    from_name: &str,
    to_name: &str,
    views: &[JourneyView],
    stats: &str,
    opt: &SearchOptions,
    service_date: &str,
    stale_notice: &str,
) -> String {
    let mut lines = Vec::new();
    lines.push(format!(
        "【{from_name} → {to_name}】  {title}{}{}{}",
        departure_text(opt),
        arrival_text(opt),
        date_text(service_date),
    ));
    if !stale_notice.is_empty() {
        lines.push(stale_notice.to_string());
    }
    if views.is_empty() {
        lines.push(String::new());
        lines.push("没有找到方案。可以放宽出发时间或增加中转次数。".to_string());
        return format!("{}\r\n", lines.join("\r\n"));
    }
    lines.push(format!("共 {} 条；{stats}", views.len()));
    lines.push(String::new());
    for view in views {
        lines.push(journey_view_text(view, true));
        lines.push(String::new());
    }
    lines.join("\r\n")
}

/// 普通模式结果文本。
#[allow(clippy::too_many_arguments)]
pub fn format_result(
    from_name: &str,
    to_name: &str,
    views: &[JourneyView],
    _stats: &str,
    opt: &SearchOptions,
    mode_title: Option<&str>,
    service_date: &str,
    soft_only_count: usize,
    stale_notice: &str,
    tight: Option<&TightTransfers>,
) -> String {
    let mut lines = Vec::new();
    let mut header = format!("【{from_name} → {to_name}】");
    if let Some(title) = mode_title {
        header.push_str("  ");
        header.push_str(title);
    }
    header.push_str(&departure_text(opt));
    header.push_str(&format!(
        "  最多中转 {} 次  最小换乘 {} 分钟",
        opt.max_transfers, opt.min_transfer_minutes
    ));
    header.push_str(&date_text(service_date));
    if opt.exclude_no_hard_seat {
        header.push_str("  已排除无硬座");
    }
    if opt.exclude_all_soft_sleeper {
        header.push_str("  已排除全软卧");
    }
    header.push_str(&arrival_text(opt));
    if !opt.transfer_note.is_empty() {
        header.push_str("  中转站：");
        header.push_str(&opt.transfer_note);
    }
    lines.push(header);
    if !stale_notice.is_empty() {
        lines.push(stale_notice.to_string());
    }
    if let Some(tight) = tight
        && views.iter().any(|view| view.tight.is_some())
    {
        lines.push(format!(
            "已补算紧凑换乘方案（允许比最小换乘少等 {} 分钟），带 ⚡ 的需要抓紧换乘",
            tight.max_slack_text(opt),
        ));
    }
    let main_pane = mode_title.is_none();
    if opt.exclude_all_soft_sleeper && soft_only_count == 0 && main_pane {
        lines.push(
            "提示：当前「全软卧」名单没有命中任何车次（默认留空）。点“编辑卧铺规则”，在“全软卧=”后面填上车次即可生效。".to_string(),
        );
    }
    if views.is_empty() {
        lines.push(String::new());
        lines.push(
            "没有找到符合条件的方案。可以尝试：放宽出发时间、增加中转次数、或取消车型/屏蔽限制。"
                .to_string(),
        );
        return format!("{}\r\n", lines.join("\r\n"));
    }
    lines.push(format!(
        "共 {} 条方案，按全程时间从短到长排序。",
        views.len()
    ));
    lines.push(String::new());
    for view in views {
        lines.push(journey_view_text(view, true));
        lines.push(String::new());
    }
    lines.join("\r\n")
}

fn departure_text(opt: &SearchOptions) -> String {
    if opt.any_time {
        "  出发时间不限".to_string()
    } else {
        format!(
            "  出发 {}–{}",
            format_hm(opt.depart_earliest),
            format_hm(opt.depart_latest)
        )
    }
}

fn arrival_text(opt: &SearchOptions) -> String {
    if opt.arrive_latest < 1439 || opt.arrive_same_day || opt.arrive_next_day {
        format!(
            "  到达 {}{} 前",
            if opt.arrive_next_day {
                "次日 "
            } else if opt.arrive_same_day {
                "当天 "
            } else {
                ""
            },
            format_hm(opt.arrive_latest)
        )
    } else {
        String::new()
    }
}

fn date_text(service_date: &str) -> String {
    if service_date.is_empty() {
        String::new()
    } else {
        format!("  数据日期 {service_date}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Leg, SequenceItem, Stop, Train};

    fn data_with_trains() -> (Timetable, usize, usize) {
        let mut data = Timetable::default();
        let a = data.new_station("甲");
        let b = data.new_station("乙");
        let c = data.new_station("丙");
        let mut group_id = 0usize;
        let mut push = |code: &str, stops: &[(usize, i32, i32)]| {
            group_id += 1;
            let mut train = Train {
                code: code.to_string(),
                type_char: code.chars().next().unwrap(),
                stops: Vec::new(),
                number_value: 0,
                tail: String::new(),
                service_date: "2026-12-01".to_string(),
                schedule_key: String::new(),
                train_no: String::new(),
                cancelled: false,
                group_id,
            };
            for &(station, arr, dep) in stops {
                train.stops.push(Stop { station, arr, dep });
            }
            data.trains.push(train);
        };
        push("G1", &[(a, 0, 480), (b, 540, 0)]);
        push("D2", &[(a, 0, 500), (c, 680, 0)]);
        push("G3", &[(b, 0, 552), (c, 620, 0)]);
        (data, a, c)
    }

    fn journey(code: &str, dep: i32, arr: i32) -> Journey {
        let leg = Leg {
            train_id: 0,
            code: code.to_string(),
            from_station: 0,
            to_station: 1,
            dep_abs: dep,
            arr_abs: arr,
            service_date: "2026-12-01".to_string(),
        };
        Journey {
            legs: vec![leg.clone()],
            city_legs: Vec::new(),
            sequence: vec![SequenceItem::Leg(leg)],
            first_dep: dep,
            arrival: arr,
            high_speed_legs: 1,
        }
    }

    #[test]
    fn tight_minutes_clamps_at_one() {
        let opt = SearchOptions {
            min_transfer_minutes: 10,
            ..SearchOptions::default()
        };
        assert_eq!(TightTransfers::tight_minutes(&opt, 4), 6);
        assert_eq!(TightTransfers::tight_minutes(&opt, 20), 1);
        assert_eq!(TightTransfers::tight_minutes(&opt, -5), 10);
    }

    #[test]
    fn min_transfer_gap_uses_smallest_connection() {
        let mut first = journey("G1", 480, 540);
        let second = Leg {
            train_id: 1,
            code: "G2".to_string(),
            from_station: 1,
            to_station: 2,
            dep_abs: 555,
            arr_abs: 700,
            service_date: "2026-12-01".to_string(),
        };
        first.legs.push(second.clone());
        first.sequence.push(SequenceItem::Leg(second));
        first.arrival = 700;
        assert_eq!(min_transfer_gap(&first), 15);
        assert_eq!(min_transfer_gap(&journey("G1", 480, 540)), 9999);
    }

    #[test]
    fn maps_product_options_to_multi_and_split() {
        let opt = SearchOptions {
            max_transfers: 2,
            min_transfer_minutes: 12,
            top_k: 8,
            ..SearchOptions::default()
        };
        let multi = build_multi_options(&opt, MOBILE_PROFILE, 5);
        assert_eq!(multi.max_transfers, 2);
        assert_eq!(multi.min_transfers, 2);
        assert_eq!(multi.min_transfer_minutes, 7);
        assert_eq!(multi.beam_width, 1400);
        assert_eq!(multi.max_expanded_states, 2_000_000);
        assert_eq!(multi.search_seconds, 12);
        assert_eq!(multi.top_k, 8);

        let split = build_split_options(&opt, DESKTOP_PROFILE, 0);
        assert_eq!(split.min_transfer_minutes, 12);
        assert_eq!(split.sub_max_transfers, 2);
        assert_eq!(split.max_labels, 12);
    }

    #[test]
    fn merge_tight_adds_only_shorter_connections_and_marks_them() {
        let (data, from, to) = data_with_trains();
        let opt = SearchOptions {
            min_transfer_minutes: 15,
            max_arrival_days: 0,
            top_k: 10,
            ..SearchOptions::default()
        };
        let mut main = search(&data, from, to, &opt);
        let before = main.len();
        let mut tracker = TightTransfers::new();
        let merged = tracker.merge_tight(&mut main, &data, from, to, &opt, 10);
        assert!(merged);
        assert!(main.len() > before);
        let tight: Vec<_> = main
            .iter()
            .filter_map(|journey| tracker.tight_transfer(journey))
            .collect();
        assert!(!tight.is_empty());
        assert!(tight.iter().all(|t| t.gap_minutes < 15));
    }

    #[test]
    fn merge_tight_is_noop_without_slack() {
        let (data, from, to) = data_with_trains();
        let opt = SearchOptions::default();
        let mut main = search(&data, from, to, &opt);
        let before = main.len();
        let mut tracker = TightTransfers::new();
        assert!(!tracker.merge_tight(&mut main, &data, from, to, &opt, 0));
        assert_eq!(main.len(), before);
    }

    #[test]
    fn formats_normal_and_mode_result_text() {
        let opt = SearchOptions {
            max_transfers: 2,
            min_transfer_minutes: 15,
            transfer_note: "乙".to_string(),
            ..SearchOptions::default()
        };
        let text = format_result(
            "甲",
            "丙",
            &[],
            "候选 0 条",
            &opt,
            None,
            "2026-12-01",
            0,
            "",
            None,
        );
        assert!(text.contains("【甲 → 丙】"));
        assert!(text.contains("最多中转 2 次"));
        assert!(text.contains("中转站：乙"));
        assert!(text.contains("没有找到符合条件的方案"));

        let mode = format_mode_result(
            "多换乘（换乘次数优先，可绕远）",
            "甲",
            "丙",
            &[],
            "候选 0 条",
            &opt,
            "",
            "使用旧快照",
        );
        assert!(mode.contains("使用旧快照"));
        assert!(mode.contains("多换乘"));
    }
}
