use super::*;
use crate::service_calendar::base_code;
use crate::train_override::{TrainOverride, apply_train_overrides};
use crate::types::Leg;

const NOW: i64 = 1_796_119_200_000; // 2026-12-01T10:00:00Z

struct FakeStore {
    text: Option<String>,
    overrides: HashMap<String, String>,
    revision: i64,
    rebuilds: usize,
}

impl FakeStore {
    fn with_text(text: &str) -> Self {
        Self {
            text: Some(text.to_string()),
            overrides: HashMap::new(),
            revision: 1,
            rebuilds: 0,
        }
    }
}

impl TrainStopStore for FakeStore {
    fn has_snapshot(&self, _service_date: &str) -> bool {
        self.text.is_some()
    }

    fn snapshot_text(&self, _service_date: &str) -> Result<Option<String>, String> {
        Ok(self.text.as_ref().map(|text| {
            let overrides: Vec<TrainOverride> = self
                .overrides
                .iter()
                .map(|(code, block)| TrainOverride::new(code, block))
                .collect();
            if overrides.is_empty() {
                text.clone()
            } else {
                apply_train_overrides(text, &overrides)
            }
        }))
    }

    fn read_train_no(&self, _service_date: &str, _train_code: &str) -> Option<String> {
        None
    }

    fn write_train_override(
        &mut self,
        record: crate::train_sync::TrainStopOverride<'_>,
    ) -> Result<i64, String> {
        self.revision += 1;
        self.overrides
            .insert(base_code(record.train_code), record.text);
        Ok(self.revision)
    }

    fn rebuild_station_index(&mut self, _service_date: &str) -> Result<(), String> {
        self.rebuilds += 1;
        Ok(())
    }
}

#[derive(Default)]
struct MemoryCache {
    values: HashMap<String, Vec<DiscoverCandidate>>,
    namespaces: Vec<String>,
}

impl DiscoveryCache for MemoryCache {
    fn get(&mut self, namespace: &str, key: &str) -> Option<Vec<DiscoverCandidate>> {
        self.values.get(&format!("{namespace}|{key}")).cloned()
    }

    fn set(
        &mut self,
        namespace: &str,
        key: &str,
        candidates: Vec<DiscoverCandidate>,
        _ttl_ms: u64,
    ) {
        self.namespaces.push(namespace.to_string());
        self.values.insert(format!("{namespace}|{key}"), candidates);
    }
}

#[derive(Default)]
struct RecordingStats {
    deltas: Vec<DiscoveryAuditDelta>,
}

impl DiscoveryStatsSink for RecordingStats {
    fn record(&mut self, delta: &DiscoveryAuditDelta) -> Result<(), String> {
        self.deltas.push(delta.clone());
        Ok(())
    }
}

fn timetable(service_date: &str, blocks: &[&str]) -> String {
    format!(
        "离线数据版本：test\n开行日期：{}\n共计{}趟\n\n{}",
        service_date.replace('-', "/"),
        blocks.len(),
        blocks.join("\n\n")
    )
}

fn options<'a>(date: &'a str, from: &'a str, to: &'a str) -> DiscoverWindowOptions<'a> {
    DiscoverWindowOptions {
        service_date: date,
        from,
        to,
        budget: None,
        ttl_ms: None,
        now_ms: NOW,
        source: None,
        source_priority: 100,
        log: None,
    }
}

fn train(code: &str, train_no: &str, from: &str, to: &str) -> DiscoveredTrain {
    DiscoveredTrain {
        code: code.to_string(),
        train_no: train_no.to_string(),
        from: from.to_string(),
        to: to.to_string(),
    }
}

fn board(trains: Vec<DiscoveredTrain>, from: &[&str], to: &[&str]) -> StationBoardResult {
    StationBoardResult {
        trains,
        queried: 2,
        by_station_name: HashMap::from([
            (
                "甲站".to_string(),
                from.iter().map(|code| code.to_string()).collect(),
            ),
            (
                "乙站".to_string(),
                to.iter().map(|code| code.to_string()).collect(),
            ),
        ]),
    }
}

fn never_fetch() -> impl FnMut(&str, &str) -> Result<Vec<String>, String> {
    |_, _| panic!("不应请求停站")
}

#[test]
fn discovers_missing_train_in_intersection_and_writes_override() {
    let mut store = FakeStore::with_text(&timetable(
        "2026-12-07",
        &["G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00"],
    ));
    let mut discover = |_date: &str, names: &[String]| {
        assert_eq!(names, ["甲站", "乙站"]);
        Ok(board(
            vec![
                train("G1", "240000G1", "甲站", "乙站"),
                train("G7", "240000G7", "甲站", "丙站"),
                train("G9", "240000G9", "甲站", "乙站"),
            ],
            &["G1", "G9"],
            &["G1", "G9", "G7"],
        ))
    };
    let mut fetch = |train_no: &str, date: &str| {
        assert_eq!(train_no, "240000G9");
        assert_eq!(date, "2026-12-07");
        Ok(vec![
            "甲站\t11:00\t11:00".to_string(),
            "乙站\t13:00\t13:00".to_string(),
        ])
    };
    let result = discover_window_trains(
        &options("2026-12-07", "甲站", "乙站"),
        &mut store,
        None,
        &mut discover,
        &mut fetch,
        None,
    )
    .unwrap();
    assert_eq!(result.candidates, 2);
    assert_eq!(result.missing, 1);
    assert_eq!(result.created, 1);
    assert_eq!(result.updated, 0);
    assert_eq!(store.rebuilds, 1);
    assert!(store.overrides["G9"].contains("甲站\t11:00\t11:00"));
}

#[test]
fn cache_hit_skips_station_board_and_filters_reverse_candidates() {
    let mut store = FakeStore::with_text(&timetable(
        "2026-12-07",
        &["G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00"],
    ));
    let mut cache = MemoryCache::default();
    cache.set(
        DISCOVERY_CACHE_NAMESPACE,
        "2026-12-07|甲站|乙站|v5",
        vec![
            DiscoverCandidate {
                code: "G1".to_string(),
                train_no: "240000G1".to_string(),
                from: "甲站".to_string(),
                to: "乙站".to_string(),
            },
            DiscoverCandidate {
                code: "G6".to_string(),
                train_no: "240000G6".to_string(),
                from: "丙站".to_string(),
                to: "甲站".to_string(),
            },
        ],
        1000,
    );
    let mut discover =
        |_: &str, _: &[String]| -> Result<StationBoardResult, String> { panic!("不应联网") };
    let result = discover_window_trains(
        &options("2026-12-07", "甲站", "乙站"),
        &mut store,
        Some(&mut cache),
        &mut discover,
        &mut never_fetch(),
        None,
    )
    .unwrap();
    assert!(result.cached);
    assert_eq!(result.queried, 0);
    assert_eq!(result.candidates, 1);
    assert_eq!(result.missing, 0);
    assert_eq!(result.attempted, 0);
}

#[test]
fn falls_back_to_departure_board_terminals_when_intersection_is_empty() {
    let mut store = FakeStore::with_text(&timetable(
        "2026-12-07",
        &["G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00"],
    ));
    let mut discover = |_: &str, _: &[String]| {
        Ok(board(
            vec![
                train("G1", "240000G1", "甲站", "乙站"),
                train("G9", "240000G9", "丙站", "乙站"),
            ],
            &["G1", "G9"],
            &["G1"],
        ))
    };
    let mut fetch = |_: &str, _: &str| {
        Ok(vec![
            "丙站\t10:00\t10:00".to_string(),
            "甲站\t12:00\t12:00".to_string(),
            "乙站\t14:00\t14:00".to_string(),
        ])
    };
    let result = discover_window_trains(
        &options("2026-12-07", "甲站", "乙站"),
        &mut store,
        None,
        &mut discover,
        &mut fetch,
        None,
    )
    .unwrap();
    assert_eq!(result.missing, 1);
    assert_eq!(result.created, 1);
    assert!(store.overrides["G9"].contains("丙站\t10:00\t10:00"));
}

#[test]
fn terminal_mismatch_does_not_spend_budget() {
    let mut store = FakeStore::with_text(&timetable(
        "2026-12-07",
        &["G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00"],
    ));
    let mut discover = |_: &str, _: &[String]| {
        Ok(board(
            vec![
                train("G1", "240000G1", "甲站", "乙站"),
                train("G7", "240000G7", "甲站", "丙站"),
            ],
            &["G1", "G7"],
            &["G1"],
        ))
    };
    let result = discover_window_trains(
        &options("2026-12-07", "甲站", "乙站"),
        &mut store,
        None,
        &mut discover,
        &mut never_fetch(),
        None,
    )
    .unwrap();
    assert_eq!(result.created, 0);
    assert!(result.reason.contains("终到"));
}

#[test]
fn filters_reverse_candidates_by_terminal_and_origin() {
    let mut store = FakeStore::with_text(&timetable(
        "2026-12-07",
        &["G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00"],
    ));
    let mut discover = |_: &str, _: &[String]| {
        Ok(board(
            vec![
                train("G1", "240000G1", "甲站", "乙站"),
                train("G5", "240000G5", "乙站", "丙站"),
                train("G6", "240000G6", "丙站", "甲站"),
            ],
            &["G1", "G5", "G6"],
            &["G1", "G5", "G6"],
        ))
    };
    let result = discover_window_trains(
        &options("2026-12-07", "甲站", "乙站"),
        &mut store,
        None,
        &mut discover,
        &mut never_fetch(),
        None,
    )
    .unwrap();
    assert_eq!(result.candidates, 1);
    assert_eq!(result.missing, 0);
    assert_eq!(result.remaining, 0);
}

#[test]
fn recalibrates_local_train_missing_query_origin() {
    let mut store = FakeStore::with_text(&timetable(
        "2026-12-07",
        &["G1\n乙站\t08:00\t08:00\n丙站\t10:00\t10:00"],
    ));
    let mut discover = |_: &str, _: &[String]| {
        Ok(board(
            vec![train("G1", "240000G1", "甲站", "丙站")],
            &["G1"],
            &["G1"],
        ))
    };
    let mut fetch = |_: &str, _: &str| {
        Ok(vec![
            "甲站\t06:00\t06:00".to_string(),
            "乙站\t08:00\t08:00".to_string(),
            "丙站\t10:00\t10:00".to_string(),
        ])
    };
    let result = discover_window_trains(
        &options("2026-12-07", "甲站", "乙站"),
        &mut store,
        None,
        &mut discover,
        &mut fetch,
        None,
    )
    .unwrap();
    assert_eq!(result.missing, 1);
    assert_eq!(result.updated, 1);
    assert!(store.overrides["G1"].contains("甲站\t06:00\t06:00"));
}

#[test]
fn local_terminal_match_is_complete_and_missing_destination_is_not() {
    let mut store = FakeStore::with_text(&timetable(
        "2026-12-07",
        &[
            "G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00",
            "G2\n甲站\t06:00\t06:00\n丙站\t08:00\t08:00",
        ],
    ));
    let mut discover = |_: &str, _: &[String]| {
        Ok(board(
            vec![
                train("G1", "240000G1", "甲站", "乙站"),
                train("G2", "240000G2", "甲站", "乙站"),
            ],
            &["G1", "G2"],
            &["G1", "G2"],
        ))
    };
    let mut fetch = |_: &str, _: &str| {
        Ok(vec![
            "甲站\t06:00\t06:00".to_string(),
            "乙站\t08:00\t08:00".to_string(),
        ])
    };
    let result = discover_window_trains(
        &options("2026-12-07", "甲站", "乙站"),
        &mut store,
        None,
        &mut discover,
        &mut fetch,
        None,
    )
    .unwrap();
    assert_eq!(result.missing, 1);
    assert_eq!(result.updated, 1);
    assert_eq!(store.overrides.len(), 1);
    assert!(store.overrides.contains_key("G2"));
}

#[test]
fn zero_budget_reports_missing_without_fetching() {
    let mut store = FakeStore::with_text(&timetable(
        "2026-12-07",
        &["G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00"],
    ));
    let mut discover = |_: &str, _: &[String]| {
        Ok(board(
            vec![train("G9", "240000G9", "甲站", "乙站")],
            &["G9"],
            &["G9"],
        ))
    };
    let mut options = options("2026-12-07", "甲站", "乙站");
    options.budget = Some(0);
    let result = discover_window_trains(
        &options,
        &mut store,
        None,
        &mut discover,
        &mut never_fetch(),
        None,
    )
    .unwrap();
    assert_eq!(result.missing, 1);
    assert_eq!(result.remaining, 1);
    assert_eq!(result.created, 0);
    assert!(result.reason.contains("预算"));
}

#[test]
fn budget_shortage_returns_remaining_count() {
    let mut store = FakeStore::with_text(&timetable(
        "2026-12-07",
        &["G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00"],
    ));
    let mut discover = |_: &str, _: &[String]| {
        Ok(board(
            vec![
                train("G2", "240000G2", "甲站", "乙站"),
                train("G3", "240000G3", "甲站", "乙站"),
            ],
            &["G2", "G3"],
            &["G2", "G3"],
        ))
    };
    let mut fetch = |_: &str, _: &str| {
        Ok(vec![
            "甲站\t11:00\t11:00".to_string(),
            "乙站\t13:00\t13:00".to_string(),
        ])
    };
    let mut options = options("2026-12-07", "甲站", "乙站");
    options.budget = Some(1);
    let result =
        discover_window_trains(&options, &mut store, None, &mut discover, &mut fetch, None)
            .unwrap();
    assert_eq!(result.missing, 2);
    assert_eq!(result.created, 1);
    assert_eq!(result.remaining, 1);
    assert_eq!(store.overrides.len(), 1);
    assert!(store.overrides.contains_key("G2"));
}

#[test]
fn reversed_stop_order_is_skipped() {
    let mut store = FakeStore::with_text(&timetable(
        "2026-12-07",
        &["G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00"],
    ));
    let mut discover = |_: &str, _: &[String]| {
        Ok(board(
            vec![train("G9", "240000G9", "丙站", "丁站")],
            &["G9"],
            &["G9"],
        ))
    };
    let mut fetch = |_: &str, _: &str| {
        Ok(vec![
            "乙站\t11:00\t11:00".to_string(),
            "甲站\t13:00\t13:00".to_string(),
        ])
    };
    let result = discover_window_trains(
        &options("2026-12-07", "甲站", "乙站"),
        &mut store,
        None,
        &mut discover,
        &mut fetch,
        None,
    )
    .unwrap();
    assert_eq!(result.created, 0);
    assert!(result.skipped[0].reason.contains("不经过"));
    assert!(store.overrides.is_empty());
}

#[test]
fn station_board_failure_is_reported_and_recorded() {
    let mut store = FakeStore::with_text(&timetable(
        "2026-12-07",
        &["G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00"],
    ));
    let mut stats = RecordingStats::default();
    let mut discover = |_: &str, _: &[String]| Err("boom".to_string());
    let result = discover_window_trains(
        &options("2026-12-07", "甲站", "乙站"),
        &mut store,
        None,
        &mut discover,
        &mut never_fetch(),
        Some(&mut stats),
    )
    .unwrap();
    assert!(result.reason.contains("车站大屏请求失败"));
    assert!(result.request_failed);
    assert_eq!(result.created, 0);
    assert_eq!(stats.deltas.len(), 1);
    assert!(stats.deltas[0].request_failed);
}

#[test]
fn missing_snapshot_does_not_write_stats() {
    let mut store = FakeStore::with_text(&timetable("2026-12-07", &[]));
    store.text = None;
    let mut stats = RecordingStats::default();
    let result = discover_window_trains(
        &options("2026-12-07", "甲站", "乙站"),
        &mut store,
        None,
        &mut |_: &str, _: &[String]| panic!("不应请求大屏"),
        &mut never_fetch(),
        Some(&mut stats),
    )
    .unwrap();
    assert!(result.reason.contains("没有快照"));
    assert!(stats.deltas.is_empty());
}

#[test]
fn fetch_failure_and_skip_are_attributed_separately() {
    let mut store = FakeStore::with_text(&timetable(
        "2026-12-07",
        &["G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00"],
    ));
    let mut stats = RecordingStats::default();
    let mut discover = |_: &str, _: &[String]| {
        Ok(board(
            vec![
                train("G9", "240000G9", "甲站", "乙站"),
                train("G10", "240000G10", "甲站", "乙站"),
            ],
            &["G9", "G10"],
            &["G9", "G10"],
        ))
    };
    let mut fetch = |train_no: &str, _: &str| {
        if train_no == "240000G9" {
            return Err("timeout".to_string());
        }
        Ok(vec![
            "乙站\t11:00\t11:00".to_string(),
            "甲站\t13:00\t13:00".to_string(),
        ])
    };
    let mut options = options("2026-12-07", "甲站", "乙站");
    options.budget = Some(2);
    let result = discover_window_trains(
        &options,
        &mut store,
        None,
        &mut discover,
        &mut fetch,
        Some(&mut stats),
    )
    .unwrap();
    assert_eq!(result.attempted, 2);
    assert_eq!(result.failed, 1);
    assert_eq!(result.skipped.len(), 1);
    let delta = &stats.deltas[0];
    assert_eq!(delta.failed, 1);
    assert_eq!(delta.skipped, 1);
    assert_eq!(delta.skip_not_in_sequence, 1);
    assert_eq!(delta.skip_other, 0);
    assert_eq!(delta.at, "2026-12-01T10:00:00.000Z");
}

#[test]
fn missing_train_no_is_attributed() {
    let mut store = FakeStore::with_text(&timetable(
        "2026-12-07",
        &["G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00"],
    ));
    let mut stats = RecordingStats::default();
    let mut discover = |_: &str, _: &[String]| {
        Ok(board(
            vec![train("G9", "", "甲站", "乙站")],
            &["G9"],
            &["G9"],
        ))
    };
    let result = discover_window_trains(
        &options("2026-12-07", "甲站", "乙站"),
        &mut store,
        None,
        &mut discover,
        &mut never_fetch(),
        Some(&mut stats),
    )
    .unwrap();
    assert!(result.skipped[0].reason.contains("train_no"));
    assert_eq!(stats.deltas[0].skipped, 1);
    assert_eq!(stats.deltas[0].skip_no_train_no, 1);
    assert_eq!(stats.deltas[0].skip_not_in_sequence, 0);
    assert_eq!(stats.deltas[0].skip_sparse_stops, 0);
    assert_eq!(stats.deltas[0].skip_other, 0);
}

#[test]
fn cache_namespace_is_stable() {
    assert_eq!(DISCOVERY_CACHE_NAMESPACE, "station-board");
}

fn leg(train_id: usize, from: usize, to: usize, service_date: &str) -> Leg {
    Leg {
        train_id,
        code: format!("G{train_id}"),
        from_station: from,
        to_station: to,
        dep_abs: 0,
        arr_abs: 60,
        service_date: service_date.to_string(),
    }
}

fn journey(legs: Vec<Leg>) -> Journey {
    let high_speed_legs = legs.len();
    Journey {
        legs,
        city_legs: Vec::new(),
        sequence: Vec::new(),
        first_dep: 0,
        arrival: 60,
        high_speed_legs,
    }
}

#[test]
fn collects_last_leg_origin_as_transfer_target() {
    let names = |id: usize| ["甲", "乙", "丙", "丁", "戊"][id].to_string();
    let first = journey(vec![leg(1, 0, 1, "2026-12-07"), leg(2, 1, 2, "2026-12-08")]);
    let second = journey(vec![leg(3, 0, 4, "2026-12-07"), leg(4, 4, 2, "2026-12-09")]);
    let single = journey(vec![leg(5, 0, 2, "2026-12-07")]);
    assert_eq!(
        collect_transfer_targets(&[first, second, single], &names, 2),
        vec![
            TransferTarget {
                service_date: "2026-12-08".to_string(),
                hub: "乙".to_string(),
            },
            TransferTarget {
                service_date: "2026-12-09".to_string(),
                hub: "戊".to_string(),
            },
        ]
    );
}

#[test]
fn transfer_targets_deduplicate_and_zero_budget_skips_requests() {
    let names = |id: usize| ["甲站", "乙站", "丙站"][id].to_string();
    let first = journey(vec![leg(1, 0, 1, "2026-12-08"), leg(2, 1, 2, "2026-12-08")]);
    let second = journey(vec![leg(3, 0, 1, "2026-12-08"), leg(4, 1, 2, "2026-12-08")]);
    let options = DiscoverTransferOptions {
        to: "丙站",
        journeys: &[first, second],
        station_name: &names,
        max_hubs: Some(2),
        per_hub_budget: Some(0),
        exclude: &[],
    };
    let mut discover = |_: &str, _: &str, _: &str, _: usize| panic!("预算为 0 不应请求");
    let result = discover_transfer_segments(&options, &mut discover).unwrap();
    assert!(!result.changed);
    assert!(result.results.is_empty());
}

#[test]
fn notice_is_empty_without_remaining_trains() {
    assert_eq!(discovery_notice(0), "");
    assert!(discovery_notice(3).contains("还有 3 趟"));
}

#[test]
fn pure_plan_filters_reverse_candidates_and_truncates_budget() {
    let snapshot = timetable(
        "2026-12-07",
        &["G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00"],
    );
    let coverage = DiscoveryCoverage::from_snapshot("2026-12-07", &snapshot, "甲站", "乙站");
    let found = board(
        vec![
            train("G1", "240000G1", "甲站", "乙站"),
            train("G6", "240000G6", "乙站", "甲站"),
            train("G8", "240000G8", "丙站", "乙站"),
            train("G9", "240000G9", "甲站", "乙站"),
        ],
        &["G1", "G6", "G9"],
        &["G1", "G6", "G8", "G9"],
    );
    let plan = plan_board_candidates(&found, "甲站", "乙站", &coverage);
    assert!(!plan.fallback_tried);
    assert_eq!(
        plan.candidates
            .iter()
            .map(|entry| entry.code.as_str())
            .collect::<Vec<_>>(),
        ["G1", "G9"]
    );

    let budget = plan_discovery_budget(&plan.candidates, &coverage, 0);
    assert_eq!(budget.candidates, 2);
    assert_eq!(budget.missing, 1);
    assert_eq!(budget.remaining, 1);
    assert_eq!(budget.budget_skipped, 1);
    assert!(budget.selected.is_empty());
    assert_eq!(
        discovery_selection_reason(2, &budget, false),
        "超出本次补全预算"
    );
}

#[test]
fn pure_plan_falls_back_when_intersection_is_already_covered() {
    let snapshot = timetable(
        "2026-12-07",
        &["G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00"],
    );
    let coverage = DiscoveryCoverage::from_snapshot("2026-12-07", &snapshot, "甲站", "乙站");
    let found = board(
        vec![train("G1", "240000G1", "甲站", "乙站")],
        &["G1"],
        &["G1"],
    );
    let plan = plan_board_candidates(&found, "甲站", "乙站", &coverage);
    assert!(plan.fallback_tried);
    assert_eq!(plan.candidates.len(), 1);
    let budget = plan_discovery_budget(&plan.candidates, &coverage, 4);
    assert_eq!(budget.missing, 0);
    assert!(budget.selected.is_empty());
    assert_eq!(
        discovery_selection_reason(2, &budget, plan.fallback_tried),
        "站对交集为空；出发站大屏也没有未入库的终到匹配车次"
    );
}

#[test]
fn pure_budget_plan_preserves_candidate_order() {
    let snapshot = timetable(
        "2026-12-07",
        &["G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00"],
    );
    let coverage = DiscoveryCoverage::from_snapshot("2026-12-07", &snapshot, "甲站", "乙站");
    let candidates = vec![
        DiscoverCandidate {
            code: "G9".to_string(),
            train_no: "240000G9".to_string(),
            from: "甲站".to_string(),
            to: "乙站".to_string(),
        },
        DiscoverCandidate {
            code: "G2".to_string(),
            train_no: "240000G2".to_string(),
            from: "甲站".to_string(),
            to: "乙站".to_string(),
        },
    ];
    let plan = plan_discovery_budget(&candidates, &coverage, 1);
    assert_eq!(
        plan.selected
            .iter()
            .map(|entry| entry.code.as_str())
            .collect::<Vec<_>>(),
        ["G9"]
    );
    assert_eq!(plan.remaining, 1);
}
