use super::*;
use crate::search_modes::DESKTOP_PROFILE;
use crate::types::{Leg, SequenceItem};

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
         丙站\t13:00\t13:00\n\
         \n\
         G5\n\
         丙站\t14:00\t14:00\n\
         丁站\t16:00\t16:00\n\
         \n\
         @cancelled\n\
         G6\n\
         甲站\t09:00\t09:00\n\
         丙站\t13:00\t13:00\n",
        "",
        0,
    );
    data.assign_groups();
    data.as_of_date = "2026-11-26".to_string();
    data
}

fn run(
    data: &Timetable,
    from: &str,
    to: &str,
    opt: &SearchOptions,
    extras: &SearchExtras,
) -> SearchOutcome {
    search_product(data, from, to, opt, DESKTOP_PROFILE, extras, None)
}

fn journey(code: &str, service_date: &str, dep_abs: i32) -> Journey {
    let leg = Leg {
        train_id: 0,
        code: code.to_string(),
        from_station: 0,
        to_station: 1,
        dep_abs,
        arr_abs: dep_abs + 60,
        service_date: service_date.to_string(),
    };
    Journey {
        legs: vec![leg.clone()],
        city_legs: Vec::new(),
        sequence: vec![SequenceItem::Leg(leg)],
        first_dep: dep_abs,
        arrival: dep_abs + 60,
        high_speed_legs: 1,
    }
}

#[test]
fn candidate_sets_cover_every_origin() {
    let data = fixture();
    let from = vec!["甲站".to_string(), "乙站".to_string()];
    let to = vec!["丙站".to_string()];
    let outcome = search_product_set(
        &data,
        &from,
        &to,
        &BTreeMap::new(),
        &SearchOptions::default(),
        DESKTOP_PROFILE,
        &SearchExtras::default(),
        None,
    );
    assert!(!outcome.journeys.is_empty());
    let origins: HashSet<usize> = outcome
        .journeys
        .iter()
        .map(|journey| journey.legs[0].from_station)
        .collect();
    assert!(origins.contains(&data.find_station("甲站").unwrap()));
    assert!(origins.contains(&data.find_station("乙站").unwrap()));
    assert!(outcome.text.contains("甲站 / 乙站"));
}

#[test]
fn candidate_city_names_expand_to_all_known_stations() {
    let data = fixture();
    let mut cities = BTreeMap::new();
    cities.insert("甲城".to_string(), vec!["甲站".to_string()]);
    cities.insert("乙城".to_string(), vec!["乙站".to_string()]);
    let outcome = search_product_set(
        &data,
        &["甲城".to_string()],
        &["丙站".to_string()],
        &cities,
        &SearchOptions::default(),
        DESKTOP_PROFILE,
        &SearchExtras::default(),
        None,
    );
    assert!(!outcome.journeys.is_empty());

    let outcome = search_product_set(
        &data,
        &["乙城".to_string()],
        &["丙站".to_string()],
        &cities,
        &SearchOptions::default(),
        DESKTOP_PROFILE,
        &SearchExtras::default(),
        None,
    );
    assert!(
        outcome
            .journeys
            .iter()
            .all(|journey| journey.legs[0].from_station == data.find_station("乙站").unwrap())
    );
}

#[test]
fn candidate_sets_reject_duplicates_and_too_many_names() {
    let data = fixture();
    let duplicates = search_product_set(
        &data,
        &["甲站".to_string(), "甲站".to_string()],
        &["丙站".to_string()],
        &BTreeMap::new(),
        &SearchOptions::default(),
        DESKTOP_PROFILE,
        &SearchExtras::default(),
        None,
    );
    assert!(duplicates.journeys.is_empty());
    assert!(duplicates.network_notice.contains("重复"));

    let too_many = search_product_set(
        &data,
        &[
            "甲站".to_string(),
            "乙站".to_string(),
            "丙站".to_string(),
            "丁站".to_string(),
            "戊站".to_string(),
        ],
        &["丙站".to_string()],
        &BTreeMap::new(),
        &SearchOptions::default(),
        DESKTOP_PROFILE,
        &SearchExtras::default(),
        None,
    );
    assert!(too_many.journeys.is_empty());
    assert!(too_many.network_notice.contains("最多 4 个"));
}

struct FakeVerifier {
    stopped: HashSet<String>,
    not_running: HashSet<String>,
    calls: usize,
    network_checks: usize,
}

impl StoppedVerifier for FakeVerifier {
    fn find_stopped(&mut self, codes: &[String], _service_date: &str) -> HashSet<String> {
        self.calls += 1;
        self.network_checks += 1;
        codes
            .iter()
            .filter(|code| self.stopped.contains(*code))
            .cloned()
            .collect()
    }

    fn find_not_running(&mut self, codes: &[String], _service_date: &str) -> HashSet<String> {
        self.calls += 1;
        self.network_checks += 1;
        codes
            .iter()
            .filter(|code| self.not_running.contains(*code))
            .cloned()
            .collect()
    }

    fn take_network_checks(&mut self) -> usize {
        std::mem::take(&mut self.network_checks)
    }
}

#[test]
fn reports_unresolved_station_and_stale_notice() {
    let data = fixture();
    let extras = SearchExtras {
        travel_date: "2026-12-01".to_string(),
        can_network: true,
        verify_online: false,
        ..SearchExtras::default()
    };
    let outcome = run(&data, "不存在", "丙站", &SearchOptions::default(), &extras);
    assert_eq!(outcome.network_notice, "没有找到出发站“不存在”。");
    assert!(outcome.journeys.is_empty());
    assert_eq!(outcome.data_as_of, "2026-11-26");
    assert_eq!(outcome.travel_date, "2026-12-01");
    assert!(outcome.stale_notice.contains("使用 2026-11-26 快照"));
    assert_eq!(outcome.mode_title, SearchMode::Normal.title());

    let same = run(&data, "甲站", "甲站", &SearchOptions::default(), &extras);
    assert_eq!(same.network_notice, "出发站与目的站相同。");
}

#[test]
fn normal_search_returns_views_and_matching_text() {
    let data = fixture();
    let opt = SearchOptions {
        allowed_types: ['G'].into_iter().collect(),
        ..SearchOptions::default()
    };
    let extras = SearchExtras::default();
    let outcome = run(&data, "甲站", "丙站", &opt, &extras);
    eprintln!(
        "journeys: {:?}",
        outcome
            .journeys
            .iter()
            .map(|j| j.legs.iter().map(|l| l.code.clone()).collect::<Vec<_>>())
            .collect::<Vec<_>>()
    );
    assert_eq!(outcome.journeys.len(), 2);
    assert_eq!(outcome.views.len(), outcome.journeys.len());
    assert!(outcome.text.contains("共 2 条方案"));
    assert!(outcome.text.contains("甲站 → 丙站"));
    assert_eq!(
        outcome.network_notice,
        "当前环境未联网核验，结果基于内置数据"
    );
    assert!(outcome.stale_notice.is_empty());
}

#[test]
fn multi_and_split_modes_use_mode_titles() {
    let data = fixture();
    let opt = SearchOptions {
        max_transfers: 1,
        top_k: 5,
        ..SearchOptions::default()
    };
    for mode in [SearchMode::Multi, SearchMode::Split] {
        let extras = SearchExtras {
            mode,
            ..SearchExtras::default()
        };
        let outcome = run(&data, "甲站", "丙站", &opt, &extras);
        assert!(!outcome.journeys.is_empty(), "{mode:?}");
        assert_eq!(outcome.mode_title, mode.title());
        assert!(outcome.text.contains(mode.title()));
        assert_eq!(outcome.views.len(), outcome.journeys.len());
    }
}

#[test]
fn unified_exit_constraints_apply_to_every_mode() {
    let data = fixture();
    let ding = data.find_station("丁站").unwrap();
    let opt = SearchOptions {
        must_pass_stations: vec![ding],
        ..SearchOptions::default()
    };
    for mode in [SearchMode::Normal, SearchMode::Multi, SearchMode::Split] {
        let extras = SearchExtras {
            mode,
            ..SearchExtras::default()
        };
        let outcome = run(&data, "甲站", "丙站", &opt, &extras);
        assert!(outcome.journeys.is_empty(), "{mode:?}");
    }

    let late = SearchOptions {
        depart_earliest: 9 * 60,
        ..SearchOptions::default()
    };
    let outcome = run(&data, "甲站", "丙站", &late, &SearchExtras::default());
    assert!(outcome.journeys.is_empty());

    let early_arrival = SearchOptions {
        allowed_types: ['G'].into_iter().collect(),
        arrive_latest: 11 * 60 + 55,
        ..SearchOptions::default()
    };
    let outcome = run(
        &data,
        "甲站",
        "丙站",
        &early_arrival,
        &SearchExtras::default(),
    );
    assert_eq!(outcome.journeys.len(), 1);
    assert_eq!(outcome.journeys[0].legs.len(), 2);
}

#[test]
fn recommends_hubs_only_when_no_journey_is_found() {
    let data = fixture();
    let opt = SearchOptions {
        depart_earliest: 13 * 60,
        ..SearchOptions::default()
    };
    let outcome = run(&data, "甲站", "丁站", &opt, &SearchExtras::default());
    assert!(outcome.journeys.is_empty());
    let hubs = outcome.hubs.expect("无直达时应推荐中转枢纽");
    assert!(hubs.iter().any(|hub| hub.station == "丙站"));
}

#[test]
fn online_verifier_requeries_after_adding_banned_schedules() {
    let data = fixture();
    let opt = SearchOptions {
        allowed_types: ['G'].into_iter().collect(),
        ..SearchOptions::default()
    };
    let extras = SearchExtras {
        travel_date: "2026-11-26".to_string(),
        can_network: true,
        verify_online: true,
        ..SearchExtras::default()
    };
    let mut verifier = FakeVerifier {
        stopped: ["G1".to_string()].into_iter().collect(),
        not_running: HashSet::new(),
        calls: 0,
        network_checks: 0,
    };
    let outcome = search_product(
        &data,
        "甲站",
        "丙站",
        &opt,
        DESKTOP_PROFILE,
        &extras,
        Some(&mut verifier),
    );
    assert_eq!(outcome.network_notice, "");
    assert_eq!(outcome.journeys.len(), 2);
    assert!(outcome.journeys[0].legs.iter().all(|leg| leg.code != "G1"));
    assert!(verifier.calls >= 1);
    assert!(
        outcome
            .stats
            .contains("已按 12306 开行日历剔除停运/未确认车 1 趟")
    );
}

#[test]
fn running_restores_cancelled_train_and_unknown_keeps_it_hidden() {
    let data = fixture();
    let extras = SearchExtras {
        travel_date: "2026-11-26".to_string(),
        can_network: true,
        verify_online: true,
        ..SearchExtras::default()
    };
    let opt = SearchOptions::default();

    let mut running = FakeVerifier {
        stopped: HashSet::new(),
        not_running: HashSet::new(),
        calls: 0,
        network_checks: 0,
    };
    let restored = search_product(
        &data,
        "甲站",
        "丙站",
        &opt,
        DESKTOP_PROFILE,
        &extras,
        Some(&mut running),
    );
    assert!(
        restored
            .journeys
            .iter()
            .any(|journey| journey.legs.iter().any(|leg| leg.code == "G6"))
    );

    let mut unknown = FakeVerifier {
        stopped: HashSet::new(),
        not_running: ["G6".to_string()].into_iter().collect(),
        calls: 0,
        network_checks: 0,
    };
    let hidden = search_product(
        &data,
        "甲站",
        "丙站",
        &opt,
        DESKTOP_PROFILE,
        &extras,
        Some(&mut unknown),
    );
    assert!(
        hidden
            .journeys
            .iter()
            .all(|journey| journey.legs.iter().all(|leg| leg.code != "G6"))
    );
    assert!(
        hidden
            .stats
            .contains("已按 12306 开行日历剔除停运/未确认车 1 趟")
    );
}

#[test]
fn cached_statuses_filter_without_repeating_network_notice() {
    let data = fixture();
    let opt = SearchOptions {
        allowed_types: ['G'].into_iter().collect(),
        ..SearchOptions::default()
    };
    let extras = SearchExtras {
        travel_date: "2026-11-26".to_string(),
        can_network: true,
        verify_online: true,
        ..SearchExtras::default()
    };
    let mut verifier = CacheOnlyVerifier {
        stopped: ["G1".to_string()].into_iter().collect(),
    };
    let outcome = search_product(
        &data,
        "甲站",
        "丙站",
        &opt,
        DESKTOP_PROFILE,
        &extras,
        Some(&mut verifier),
    );
    assert_eq!(outcome.journeys.len(), 2);
    assert!(outcome.journeys[0].legs.iter().all(|leg| leg.code != "G1"));
    assert!(!outcome.stats.contains("已按 12306"));
}

struct CacheOnlyVerifier {
    stopped: HashSet<String>,
}

impl StoppedVerifier for CacheOnlyVerifier {
    fn find_stopped(&mut self, codes: &[String], _service_date: &str) -> HashSet<String> {
        codes
            .iter()
            .filter(|code| self.stopped.contains(*code))
            .cloned()
            .collect()
    }

    fn find_not_running(&mut self, _codes: &[String], _service_date: &str) -> HashSet<String> {
        HashSet::new()
    }
}

#[test]
fn offline_cancellations_feed_banned_schedules_and_codes() {
    let mut data = fixture();
    let mut opt = SearchOptions::default();
    apply_offline_cancellations(&data, &mut opt);
    assert!(opt.banned_schedules.contains("2026-11-26:G6"));

    let g6 = data
        .trains
        .iter()
        .position(|train| train.code == "G6")
        .unwrap();
    data.trains[g6].service_date.clear();
    let mut opt = SearchOptions::default();
    apply_offline_cancellations(&data, &mut opt);
    assert!(opt.banned.contains(&"G6".to_string()));
}

#[test]
fn filter_stopped_matches_schedule_key_and_base_code() {
    let journeys = vec![
        journey("G1", "2026-11-26", 8 * 60),
        journey("G2B", "2026-11-27", 9 * 60),
        journey("K3", "2026-11-26", 10 * 60),
    ];
    let mut stopped = HashSet::new();
    stopped.insert("2026-11-26:G1".to_string());
    stopped.insert("G2".to_string());
    let kept = filter_stopped(&journeys, &stopped);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].legs[0].code, "K3");
}

#[test]
fn collects_codes_by_service_day_or_departure_day() {
    let journeys = vec![
        journey("G1B", "2026-11-27", 8 * 60),
        journey("K2", "2026-11-28", 24 * 60 + 60),
    ];
    let by_day = collect_journey_codes_by_day(&journeys, "2026-11-26");
    assert_eq!(by_day.get(&1), Some(&vec!["G1".to_string()]));
    assert_eq!(by_day.get(&2), Some(&vec!["K2".to_string()]));

    let by_departure = collect_journey_codes_by_day(&journeys, "");
    assert_eq!(by_departure.get(&0), Some(&vec!["G1".to_string()]));
    assert_eq!(by_departure.get(&1), Some(&vec!["K2".to_string()]));
    assert!(collect_journey_codes(&journeys).contains(&"K2".to_string()));
}
