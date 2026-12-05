use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use train_core::seat_rules::SeatRules;
use train_core::{
    DEFAULT_TRANSFER_MAX_HUBS, DEFAULT_TRANSFER_MAX_JOURNEYS, DiscoverTransferOptions,
    DiscoverTransferResult, DiscoverWindowResult, Journey, Timetable, discovery_notice,
};
use train_host::data::LoadedData;
use train_host::search::{DiscoveryRequest, SearchJourneys, run_search_with_discovery};
use train_host::search_discovery::QueryDiscoveryPort;

struct TestOutcome {
    journeys: Vec<Journey>,
}

impl SearchJourneys for TestOutcome {
    fn journeys(&self) -> &[Journey] {
        &self.journeys
    }
}

#[derive(Clone)]
struct TransferCall {
    to: String,
    max_hubs: Option<usize>,
    per_hub_budget: Option<i64>,
    exclude: Vec<String>,
    journeys: usize,
}

struct FakeDiscovery {
    log: Rc<RefCell<Vec<&'static str>>>,
    direct_results: VecDeque<Result<DiscoverWindowResult, String>>,
    transfer_results: VecDeque<Result<DiscoverTransferResult, String>>,
    direct_calls: usize,
    transfer_calls: usize,
    transfer_options: Vec<TransferCall>,
    plan_effects: Vec<(String, String, String, usize, usize)>,
    plan_error: Option<String>,
}

impl FakeDiscovery {
    fn new(log: Rc<RefCell<Vec<&'static str>>>) -> Self {
        Self {
            log,
            direct_results: VecDeque::new(),
            transfer_results: VecDeque::new(),
            direct_calls: 0,
            transfer_calls: 0,
            transfer_options: Vec::new(),
            plan_effects: Vec::new(),
            plan_error: None,
        }
    }
}

impl QueryDiscoveryPort for FakeDiscovery {
    fn direct(
        &mut self,
        _service_date: &str,
        _from: &str,
        _to: &str,
    ) -> Result<DiscoverWindowResult, String> {
        self.log.borrow_mut().push("direct");
        self.direct_calls += 1;
        self.direct_results
            .pop_front()
            .unwrap_or_else(|| Ok(window_result(0, 0, 0)))
    }

    fn transfer(
        &mut self,
        options: &DiscoverTransferOptions<'_>,
    ) -> Result<DiscoverTransferResult, String> {
        self.log.borrow_mut().push("transfer");
        self.transfer_calls += 1;
        self.transfer_options.push(TransferCall {
            to: options.to.to_string(),
            max_hubs: options.max_hubs,
            per_hub_budget: options.per_hub_budget,
            exclude: options.exclude.to_vec(),
            journeys: options.journeys.len(),
        });
        self.transfer_results
            .pop_front()
            .unwrap_or_else(|| Ok(DiscoverTransferResult::default()))
    }

    fn record_plan_effect(
        &mut self,
        service_date: &str,
        from: &str,
        to: &str,
        plans_before: usize,
        plans_after: usize,
    ) -> Result<(), String> {
        self.log.borrow_mut().push("plan");
        if let Some(error) = &self.plan_error {
            return Err(error.clone());
        }
        self.plan_effects.push((
            service_date.to_string(),
            from.to_string(),
            to.to_string(),
            plans_before,
            plans_after,
        ));
        Ok(())
    }
}

fn loaded_data() -> LoadedData {
    LoadedData {
        timetable: Timetable::default(),
        seat_rules: SeatRules::default(),
    }
}

fn journey() -> Journey {
    Journey {
        legs: Vec::new(),
        city_legs: Vec::new(),
        sequence: Vec::new(),
        first_dep: 0,
        arrival: 0,
        high_speed_legs: 0,
    }
}

fn window_result(created: usize, updated: usize, remaining: usize) -> DiscoverWindowResult {
    DiscoverWindowResult {
        service_date: "2026-12-01".to_string(),
        from: "北京南".to_string(),
        to: "上海虹桥".to_string(),
        reason: String::new(),
        cached: false,
        queried: 0,
        candidates: 0,
        missing: 0,
        remaining,
        attempted: 0,
        created,
        updated,
        unchanged: 0,
        failed: 0,
        budget_skipped: 0,
        request_failed: false,
        skipped: Vec::new(),
    }
}

#[test]
fn no_date_skips_discovery_entirely() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut fake = FakeDiscovery::new(log.clone());
    let mut searches = 0;
    let run = run_search_with_discovery(
        DiscoveryRequest {
            port: Some(&mut fake),
            service_date: None,
            budget: 4,
            from_name: "北京南",
            to_name: "上海虹桥",
        },
        loaded_data(),
        || Ok(loaded_data()),
        |_| {
            log.borrow_mut().push("search");
            searches += 1;
            Ok(TestOutcome {
                journeys: Vec::new(),
            })
        },
    )
    .unwrap();

    assert_eq!(*log.borrow(), vec!["search"]);
    assert_eq!(searches, 1);
    assert_eq!(fake.direct_calls, 0);
    assert_eq!(fake.transfer_calls, 0);
    assert_eq!(run.pending, 0);
}

#[test]
fn direct_discovery_reloads_before_first_search() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut fake = FakeDiscovery::new(log.clone());
    fake.direct_results.push_back(Ok(window_result(1, 0, 2)));
    let mut saw_reload_on_search = false;
    let run = run_search_with_discovery(
        DiscoveryRequest {
            port: Some(&mut fake),
            service_date: Some("2026-12-01"),
            budget: 4,
            from_name: "北京南",
            to_name: "上海虹桥",
        },
        loaded_data(),
        || {
            log.borrow_mut().push("reload");
            Ok(loaded_data())
        },
        |_| {
            saw_reload_on_search = log.borrow().last() == Some(&"reload");
            log.borrow_mut().push("search");
            Ok(TestOutcome {
                journeys: vec![journey()],
            })
        },
    )
    .unwrap();

    assert_eq!(
        *log.borrow(),
        vec!["direct", "reload", "search", "transfer"]
    );
    assert!(saw_reload_on_search);
    assert_eq!(run.pending, 2);
    assert_eq!(fake.direct_calls, 1);
}

#[test]
fn transfer_is_skipped_for_zero_or_too_many_journeys() {
    for count in [0usize, DEFAULT_TRANSFER_MAX_JOURNEYS + 1] {
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut fake = FakeDiscovery::new(log);
        let run = run_search_with_discovery(
            DiscoveryRequest {
                port: Some(&mut fake),
                service_date: Some("2026-12-01"),
                budget: 4,
                from_name: "北京南",
                to_name: "上海虹桥",
            },
            loaded_data(),
            || Ok(loaded_data()),
            |_| {
                Ok(TestOutcome {
                    journeys: (0..count).map(|_| journey()).collect(),
                })
            },
        )
        .unwrap();

        assert_eq!(run.outcome.journeys.len(), count);
        assert_eq!(fake.transfer_calls, 0);
        assert!(fake.plan_effects.is_empty());
    }
}

#[test]
fn transfer_segment_discovery_uses_budget_and_records_effect() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut fake = FakeDiscovery::new(log.clone());
    let transfer = DiscoverTransferResult {
        changed: true,
        remaining: 3,
        results: vec![window_result(1, 0, 3)],
    };
    fake.transfer_results.push_back(Ok(transfer));
    let mut searches = 0;
    let mut reloads = 0;
    let run = run_search_with_discovery(
        DiscoveryRequest {
            port: Some(&mut fake),
            service_date: Some("2026-12-01"),
            budget: 5,
            from_name: "北京南",
            to_name: "上海虹桥",
        },
        loaded_data(),
        || {
            log.borrow_mut().push("reload");
            reloads += 1;
            Ok(loaded_data())
        },
        |_| {
            log.borrow_mut().push("search");
            searches += 1;
            let count = if searches == 1 { 2 } else { 1 };
            Ok(TestOutcome {
                journeys: (0..count).map(|_| journey()).collect(),
            })
        },
    )
    .unwrap();

    assert_eq!(
        *log.borrow(),
        vec!["direct", "search", "transfer", "reload", "search", "plan"]
    );
    assert_eq!(searches, 2);
    assert_eq!(reloads, 1);
    assert_eq!(run.outcome.journeys.len(), 1);
    assert_eq!(run.pending, 3);
    assert_eq!(
        fake.transfer_options[0].per_hub_budget,
        Some(5usize.div_ceil(DEFAULT_TRANSFER_MAX_HUBS) as i64)
    );
    assert_eq!(
        fake.transfer_options[0].max_hubs,
        Some(DEFAULT_TRANSFER_MAX_HUBS)
    );
    assert_eq!(fake.transfer_options[0].to, "上海虹桥");
    assert_eq!(fake.transfer_options[0].exclude, vec!["北京南"]);
    assert_eq!(fake.transfer_options[0].journeys, 2);
    assert_eq!(
        fake.plan_effects,
        vec![(
            "2026-12-01".to_string(),
            "北京南".to_string(),
            "上海虹桥".to_string(),
            2,
            1,
        )]
    );
    assert!(!discovery_notice(run.pending as i64).is_empty());
}

#[test]
fn discovery_and_stats_failures_degrade_without_failing_search() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut fake = FakeDiscovery::new(log.clone());
    fake.direct_results
        .push_back(Err("车站大屏失败".to_string()));
    fake.transfer_results
        .push_back(Err("换乘段失败".to_string()));
    let run = run_search_with_discovery(
        DiscoveryRequest {
            port: Some(&mut fake),
            service_date: Some("2026-12-01"),
            budget: 4,
            from_name: "北京南",
            to_name: "上海虹桥",
        },
        loaded_data(),
        || Ok(loaded_data()),
        |_| {
            log.borrow_mut().push("search");
            Ok(TestOutcome {
                journeys: vec![journey()],
            })
        },
    )
    .unwrap();

    assert_eq!(*log.borrow(), vec!["direct", "search", "transfer"]);
    assert_eq!(run.outcome.journeys.len(), 1);
    assert_eq!(run.pending, 0);
    assert!(fake.plan_effects.is_empty());

    let log = Rc::new(RefCell::new(Vec::new()));
    let mut fake = FakeDiscovery::new(log);
    let transfer = DiscoverTransferResult {
        results: vec![window_result(1, 0, 0)],
        ..Default::default()
    };
    fake.transfer_results.push_back(Ok(transfer));
    fake.plan_error = Some("统计写入失败".to_string());
    let run = run_search_with_discovery(
        DiscoveryRequest {
            port: Some(&mut fake),
            service_date: Some("2026-12-01"),
            budget: 4,
            from_name: "北京南",
            to_name: "上海虹桥",
        },
        loaded_data(),
        || Ok(loaded_data()),
        |_| {
            Ok(TestOutcome {
                journeys: vec![journey()],
            })
        },
    )
    .unwrap();

    assert_eq!(run.outcome.journeys.len(), 1);
    assert!(fake.plan_effects.is_empty());
}

#[test]
fn failed_reload_keeps_original_search_data() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut fake = FakeDiscovery::new(log);
    fake.direct_results.push_back(Ok(window_result(1, 0, 1)));
    let run = run_search_with_discovery(
        DiscoveryRequest {
            port: Some(&mut fake),
            service_date: Some("2026-12-01"),
            budget: 4,
            from_name: "北京南",
            to_name: "上海虹桥",
        },
        loaded_data(),
        || Err(anyhow::anyhow!("重新载入失败")),
        |_| {
            Ok(TestOutcome {
                journeys: vec![journey()],
            })
        },
    )
    .unwrap();

    assert_eq!(run.outcome.journeys.len(), 1);
    assert_eq!(run.pending, 1);
}
