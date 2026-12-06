//! 产品级 `search`：日期窗口、按需同步、补全、三种模式与结果渲染。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Instant;

use anyhow::{Result, bail};
use serde::Serialize;
use train_core::{
    DEFAULT_SNAPSHOT_MAX_ATTEMPTS, DESKTOP_PROFILE, JourneyCityLine, JourneyLegLine, JourneyView,
    JourneyViewLine, MOBILE_PROFILE, PerfProfile, SearchExtras, SearchOutcome, SearchRequest,
    SnapshotSyncReport, StoppedVerifier, TrainStopStore, is_fresh, is_iso_date,
    journey_view::TightTransfer, search_product,
};
use train_host::data::{current_local_date, resolve_read_data_dir_with_source};
use train_host::data_source::{UpstreamOrigins, load_cached_origins};
use train_host::lulutong_update::LuLuTongMaterializer;
use train_host::search::{open_query_discovery, validate_discovery_budget};
use train_host::search_discovery::QueryDiscoveryPort;
use train_host::search_run::{
    DEFAULT_SEARCH_SYNC_RETRY_MS, SearchPorts, SearchRunRequest, SnapshotSyncConfig,
    SnapshotSyncRequest, SnapshotSyncRunner, StationPolicy,
};
use train_host::service_status::{NetworkStoppedVerifier, ServiceStatusStore};
use train_host::snapshots::{
    DEFAULT_IDENTITY_BUDGET, IdentityFiller, SqliteIdentityStore, SqliteSnapshotLedger,
    open_snapshots_db, resolve_snapshot_db,
};

use crate::args::{ProfileArg, SearchArgs};
use crate::output::{SnapshotSyncFailureJson, print_json};

const SEARCH_SYNC_TTL_MS: i64 = 10 * 60 * 1000;

struct CliSyncRunner {
    data_dir: PathBuf,
    cache_dir: PathBuf,
    db_path: PathBuf,
    ttl_ms: i64,
    origins: UpstreamOrigins,
}

impl SnapshotSyncRunner for CliSyncRunner {
    fn has(&self, service_date: &str) -> bool {
        SqliteSnapshotLedger::open(&self.db_path)
            .map(|ledger| TrainStopStore::has_snapshot(&ledger, service_date))
            .unwrap_or(false)
    }

    fn is_fresh(&self, service_date: &str, now_ms: i64) -> bool {
        let Ok(ledger) = SqliteSnapshotLedger::open(&self.db_path) else {
            return false;
        };
        if !TrainStopStore::has_snapshot(&ledger, service_date) {
            return false;
        }
        let Ok(day) = ledger.get_day(service_date) else {
            return false;
        };
        is_fresh(day.as_ref(), now_ms, self.ttl_ms)
    }

    fn sync(&self, request: &SnapshotSyncRequest) -> Result<SnapshotSyncReport, String> {
        let mut ledger =
            SqliteSnapshotLedger::open(&self.db_path).map_err(|error| error.to_string())?;
        let identity = IdentityFiller::new(
            self.db_path.clone(),
            self.cache_dir.clone(),
            DEFAULT_IDENTITY_BUDGET,
            self.origins.clone(),
            |line| eprintln!("[snapshots] {line}"),
        );
        let materializer = LuLuTongMaterializer::new(
            self.cache_dir.clone(),
            self.data_dir.clone(),
            request.now_ms,
            false,
            |line| eprintln!("[snapshots] {line}"),
        );
        let mut sync = train_core::SnapshotSynchronizer::new(&mut ledger, materializer)
            .with_limits(self.ttl_ms, DEFAULT_SNAPSHOT_MAX_ATTEMPTS)
            .with_identity_filler(identity);
        sync.sync_window(
            &request.travel_date,
            request.days,
            request.budget,
            request.now_ms,
        )
    }
}

struct CliSearchPorts {
    data_dir: PathBuf,
    db_path: PathBuf,
    no_discover: bool,
    budget: usize,
    origins: UpstreamOrigins,
}

impl SearchPorts for CliSearchPorts {
    fn discovery(
        &self,
        service_date: &str,
        from_id: usize,
        to_id: usize,
    ) -> Option<Box<dyn QueryDiscoveryPort + Send>> {
        open_query_discovery(
            &self.data_dir,
            Some(&self.db_path),
            Some(service_date),
            self.no_discover,
            self.budget,
            from_id,
            to_id,
        )
        .map(|discovery| Box::new(discovery) as Box<dyn QueryDiscoveryPort + Send>)
    }

    fn verifier(&self) -> Option<Box<dyn StoppedVerifier + Send>> {
        let now_ms = jiff::Timestamp::now().as_millisecond();
        let store: Option<Box<dyn ServiceStatusStore>> =
            match SqliteIdentityStore::open(&self.db_path) {
                Ok(store) => Some(Box::new(store)),
                Err(error) => {
                    eprintln!("逐车状态缓存不可用（不影响搜索）：{error}");
                    None
                }
            };
        Some(Box::new(NetworkStoppedVerifier::new(
            &self.origins,
            store,
            now_ms,
        )))
    }
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum SequenceJson {
    Train { index: usize },
    City { index: usize },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LegJson {
    train: String,
    service_date: String,
    from: String,
    to: String,
    depart: String,
    arrive: String,
    depart_minutes: i32,
    arrive_minutes: i32,
    duration_minutes: i32,
    from_platform: String,
    to_platform: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CityLegJson {
    from: String,
    to: String,
    start: String,
    end: String,
    minutes: i32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PlanJson {
    summary: String,
    depart: String,
    arrive: String,
    duration: String,
    duration_minutes: i32,
    transfers: usize,
    high_speed_legs: usize,
    legs: Vec<LegJson>,
    city_legs: Vec<CityLegJson>,
    sequence: Vec<SequenceJson>,
    tight: Option<TightTransfer>,
}

fn leg_json(line: &JourneyLegLine) -> LegJson {
    LegJson {
        train: line.train_code.clone(),
        service_date: line.service_date.clone(),
        from: line.from_station.clone(),
        to: line.to_station.clone(),
        depart: line.depart_text.clone(),
        arrive: line.arrive_text.clone(),
        depart_minutes: line.depart_minutes,
        arrive_minutes: line.arrive_minutes,
        duration_minutes: line.duration_minutes,
        from_platform: line.from_platform.clone(),
        to_platform: line.to_platform.clone(),
    }
}

fn city_leg_json(line: &JourneyCityLine) -> CityLegJson {
    CityLegJson {
        from: line.from_station.clone(),
        to: line.to_station.clone(),
        start: line.start_text.clone(),
        end: line.end_text.clone(),
        minutes: line.minutes,
    }
}

fn plan_json(view: &JourneyView) -> PlanJson {
    let mut legs = Vec::new();
    let mut city_legs = Vec::new();
    let mut sequence = Vec::new();
    for line in &view.lines {
        match line {
            JourneyViewLine::Leg(leg) => {
                sequence.push(SequenceJson::Train { index: legs.len() });
                legs.push(leg_json(leg));
            }
            JourneyViewLine::City(city) => {
                sequence.push(SequenceJson::City {
                    index: city_legs.len(),
                });
                city_legs.push(city_leg_json(city));
            }
            JourneyViewLine::Wait { .. } | JourneyViewLine::Arrive { .. } => {}
        }
    }
    PlanJson {
        summary: view.header.text.clone(),
        depart: view.depart_text.clone(),
        arrive: view.arrive_text.clone(),
        duration: view.header.duration_text.clone(),
        duration_minutes: view.duration_minutes,
        transfers: view.transfer_count,
        high_speed_legs: view.high_speed_legs,
        legs,
        city_legs,
        sequence,
        tight: view.tight,
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SyncJson {
    refreshed: Vec<String>,
    failed: Vec<SnapshotSyncFailureJson>,
    skipped: Vec<String>,
    remaining: usize,
}

fn sync_json(report: &SnapshotSyncReport) -> SyncJson {
    SyncJson {
        refreshed: report.refreshed.clone(),
        failed: report
            .failed
            .iter()
            .map(|failure| SnapshotSyncFailureJson {
                service_date: failure.service_date.clone(),
                status: failure.status.as_str().to_string(),
                message: failure.message.clone(),
            })
            .collect(),
        skipped: report.skipped.clone(),
        remaining: report.remaining,
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OutcomeJson {
    travel_date: String,
    data_date: String,
    data_as_of: String,
    stale_notice: String,
    stats: String,
    notice: String,
    count: usize,
    hubs: Vec<train_core::HubRecommendation>,
    plans: Vec<PlanJson>,
    discovery_notice: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    sync: Option<SyncJson>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SingleSearchJson {
    from: String,
    to: String,
    mode: &'static str,
    verified: bool,
    data_version: String,
    #[serde(flatten)]
    outcome: OutcomeJson,
    data_dir: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MultiSearchJson {
    from: String,
    to: String,
    mode: &'static str,
    verified: bool,
    data_version: String,
    data_dir: String,
    travel_dates: Vec<String>,
    count: usize,
    dates: Vec<OutcomeJson>,
}

struct DateResult {
    travel_date: String,
    from_name: String,
    to_name: String,
    data_version: String,
    outcome: SearchOutcome,
    discovery_notice: String,
    sync: Option<SnapshotSyncReport>,
}

fn profile_of(profile: ProfileArg) -> PerfProfile {
    match profile {
        ProfileArg::Desktop => DESKTOP_PROFILE,
        ProfileArg::Mobile => MOBILE_PROFILE,
    }
}

fn request_of(args: &SearchArgs) -> SearchRequest {
    SearchRequest {
        max_transfers: args.max_transfers as usize,
        min_transfer_minutes: args.min_transfer,
        result_limit: args.top as usize,
        allowed_types: args.allowed_types().into_iter().collect(),
        banned_train_numbers: args
            .ban
            .iter()
            .flat_map(|list| list.0.iter().cloned())
            .collect(),
        earliest_departure: args.depart.unwrap_or(0),
        latest_departure: args.depart_before.unwrap_or(1439),
        earliest_arrival: args.arrive_after.unwrap_or(0),
        latest_arrival: args.arrive_before.unwrap_or(1439),
        arrival_must_be_same_day: args.same_day,
        arrival_must_be_next_day: args.next_day,
        any_departure_time: args.any_time,
        include_same_city_at_origin: args.same_city,
        include_same_city_at_destination: false,
        transfer_stations: flatten(&args.transfer_station),
        must_pass_stations: flatten(&args.must_pass),
        restrict_transfers_to_stations: !args.transfer_station.is_empty(),
        max_arrival_days: 4,
        exclude_no_hard_seat: args.exclude_no_hard_seat,
        exclude_all_soft_sleeper: args.exclude_soft_sleeper,
        allow_same_city_transfer: true,
        start_minutes: -1,
        allow_overnight_transfer: args.overnight,
    }
}

fn flatten(lists: &[crate::args::SeparatedList]) -> Vec<String> {
    lists
        .iter()
        .flat_map(|list| list.0.iter().cloned())
        .collect()
}

fn travel_dates(args: &SearchArgs) -> Result<Vec<String>> {
    if let Some(dates) = &args.dates {
        return Ok(dates.0.clone());
    }
    if let Some(date) = &args.date {
        return Ok(vec![date.clone()]);
    }
    let today = current_local_date();
    if !is_iso_date(&today) {
        bail!("无法确定今天的日期：{today}");
    }
    Ok(vec![today])
}

pub(crate) fn run_search(args: SearchArgs) -> Result<()> {
    validate_discovery_budget(args.discover_budget as usize)?;
    let dates = travel_dates(&args)?;
    let (data_dir, source) = resolve_read_data_dir_with_source(args.data_dir.as_deref())?;
    let db_path = resolve_snapshot_db(&data_dir, args.db.as_deref());
    open_snapshots_db(&db_path)?;
    let cache_dir = train_host::data::resolve_snapshot_cache_dir(None);
    let started = Instant::now();
    let origins = load_cached_origins(&data_dir).unwrap_or_else(|error| {
        eprintln!("读取在线入口失败，联网增强将不可用：{error}");
        Default::default()
    });
    if args.verbose {
        eprintln!("[cli] 数据目录：{}（{source}）", data_dir.display());
    }

    let runner = CliSyncRunner {
        data_dir: data_dir.clone(),
        cache_dir: cache_dir.clone(),
        db_path: db_path.clone(),
        ttl_ms: SEARCH_SYNC_TTL_MS,
        origins: origins.clone(),
    };
    let ports = CliSearchPorts {
        data_dir: data_dir.clone(),
        db_path: db_path.clone(),
        no_discover: args.no_discover,
        budget: args.discover_budget as usize,
        origins,
    };
    let failures: Mutex<HashMap<String, i64>> = Mutex::new(HashMap::new());
    let sync_config = args.sync.then_some(SnapshotSyncConfig {
        runner: &runner,
        failures: &failures,
        retry_ms: DEFAULT_SEARCH_SYNC_RETRY_MS,
        budget: args.sync_budget as usize,
    });
    let request = request_of(&args);
    let mode = args.mode.search_mode();
    let profile = profile_of(args.profile);
    let verify = !args.no_verify;
    let multi_date = dates.len() > 1;
    let mut results = Vec::with_capacity(dates.len());

    for travel_date in &dates {
        let date_started = Instant::now();
        let run = train_host::search_run::run(
            SearchRunRequest {
                data_dir: &data_dir,
                db: Some(&db_path),
                service_date: Some(travel_date),
                max_arrival_days: 4,
                from: &args.from,
                to: &args.to,
                station_policy: StationPolicy::Optional,
                discovery_budget: args.discover_budget as usize,
                ports: Some(&ports),
                sync: sync_config,
            },
            |loaded, _context| {
                let mut options = request
                    .resolve(&loaded.timetable)
                    .map_err(|error| anyhow::anyhow!(error.to_string()))?;
                options.bed_rules = Some(loaded.seat_rules.clone());
                Ok(options)
            },
            |data, options, context| {
                let extras = SearchExtras {
                    mode,
                    slack: args.slack,
                    travel_date: travel_date.clone(),
                    can_network: true,
                    verify_online: verify,
                };
                Ok(search_product(
                    data,
                    &args.from,
                    &args.to,
                    options,
                    profile,
                    &extras,
                    context.verifier.take(),
                ))
            },
        )?;

        let prefix = if multi_date {
            format!("[{travel_date}] ")
        } else {
            String::new()
        };
        if let Some(report) = &run.sync.report {
            eprintln!(
                "{prefix}按需同步：刷新 {} 个服务日，失败 {}，仍需刷新 {}",
                report.refreshed.len(),
                report.failed.len(),
                report.remaining
            );
            if !report.failed.is_empty() {
                let failures: Vec<String> = report
                    .failed
                    .iter()
                    .map(|item| format!("{}（{}）", item.service_date, item.status.as_str()))
                    .collect();
                eprintln!("{prefix}同步失败但不影响查询：{}", failures.join("、"));
            }
        } else if !run.sync.notice.is_empty() {
            eprintln!("{prefix}提示：{}", run.sync.notice);
        }
        if args.verbose {
            eprintln!(
                "[cli] {travel_date} 查询耗时 {}ms",
                date_started.elapsed().as_millis()
            );
        }
        results.push(DateResult {
            travel_date: travel_date.clone(),
            from_name: run.from_name,
            to_name: run.to_name,
            data_version: run.data.timetable.data_version.clone(),
            outcome: run.outcome,
            discovery_notice: run.discovery_notice,
            sync: run.sync.report,
        });
    }

    if args.verbose {
        eprintln!("[cli] 初始化与查询耗时 {}ms", started.elapsed().as_millis());
    }
    let first = results
        .first()
        .ok_or_else(|| anyhow::anyhow!("没有执行任何日期查询"))?;

    if args.json {
        if multi_date {
            let count = results
                .iter()
                .map(|result| result.outcome.journeys.len())
                .sum();
            print_json(&MultiSearchJson {
                from: first.from_name.clone(),
                to: first.to_name.clone(),
                mode: mode.as_str(),
                verified: verify,
                data_version: first.data_version.clone(),
                data_dir: data_dir.display().to_string(),
                travel_dates: results.iter().map(|r| r.travel_date.clone()).collect(),
                count,
                dates: results.iter().map(outcome_json).collect(),
            })?;
            return Ok(());
        }
        print_json(&SingleSearchJson {
            from: first.from_name.clone(),
            to: first.to_name.clone(),
            mode: mode.as_str(),
            verified: verify,
            data_version: first.data_version.clone(),
            outcome: outcome_json(first),
            data_dir: data_dir.display().to_string(),
        })?;
        return Ok(());
    }

    let mut texts = Vec::with_capacity(results.len());
    for result in &results {
        let mut text = if !result.outcome.text.is_empty() {
            result.outcome.text.clone()
        } else if !result.outcome.network_notice.is_empty() {
            result.outcome.network_notice.clone()
        } else {
            "没有找到符合条件的方案。".to_string()
        };
        if let Some(hubs) = &result.outcome.hubs
            && !hubs.is_empty()
        {
            text = format!(
                "{}\r\n\r\n{}",
                text.trim_end(),
                train_core::hub_recommendation_text(hubs, 10)
            );
        }
        let prefix = if multi_date {
            format!("===== 乘车日 {} =====\n", result.travel_date)
        } else {
            String::new()
        };
        texts.push(format!("{prefix}{}", text.trim_end()));
        let notice_prefix = if multi_date {
            format!("[{}] ", result.travel_date)
        } else {
            String::new()
        };
        if !result.outcome.stale_notice.is_empty() && !text.contains(&result.outcome.stale_notice) {
            eprintln!("{notice_prefix}提示：{}", result.outcome.stale_notice);
        }
        if !result.discovery_notice.is_empty() {
            eprintln!("{notice_prefix}提示：{}", result.discovery_notice);
        }
    }
    println!("{}", texts.join("\n\n"));
    if !verify {
        eprintln!("提示：已用 --no-verify 关闭 12306 停运核验，结果基于离线数据。");
    }
    Ok(())
}

fn outcome_json(result: &DateResult) -> OutcomeJson {
    let outcome = &result.outcome;
    OutcomeJson {
        travel_date: outcome.travel_date.clone(),
        data_date: outcome.data_as_of.clone(),
        data_as_of: outcome.data_as_of.clone(),
        stale_notice: outcome.stale_notice.clone(),
        stats: outcome.stats.clone(),
        notice: outcome.network_notice.clone(),
        count: outcome.journeys.len(),
        hubs: outcome.hubs.clone().unwrap_or_default(),
        plans: outcome.views.iter().map(plan_json).collect(),
        discovery_notice: result.discovery_notice.clone(),
        sync: result.sync.as_ref().map(sync_json),
    }
}
