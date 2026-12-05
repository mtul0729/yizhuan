use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use train_core::{
    Journey, MultiOptions, MultiTransferSearch, SearchOptions, SegmentSplitSearch, SplitOptions,
    StoppedVerifier, Timetable, direct_search, format_duration, format_hm, format_hm_with_day,
    is_iso_date, resolve_station,
};
use train_host::data::load_search_data;
use train_host::search::{open_query_discovery, validate_discovery_budget};
use train_host::search_discovery::QueryDiscoveryPort;
use train_host::search_run::{SearchPorts, SearchRunRequest, StationPolicy};

use crate::args::*;
use crate::output::*;

struct CliSearchPorts {
    data_dir: PathBuf,
    db: Option<PathBuf>,
    date: Option<String>,
    no_discover: bool,
    budget: usize,
}

impl CliSearchPorts {
    fn new(
        data_dir: &Path,
        db: Option<&Path>,
        date: Option<&str>,
        no_discover: bool,
        budget: usize,
    ) -> Self {
        Self {
            data_dir: data_dir.to_path_buf(),
            db: db.map(Path::to_path_buf),
            date: date.map(str::to_string),
            no_discover,
            budget,
        }
    }
}

impl SearchPorts for CliSearchPorts {
    fn discovery(
        &self,
        _service_date: &str,
        from_id: usize,
        to_id: usize,
    ) -> Option<Box<dyn QueryDiscoveryPort + Send>> {
        open_query_discovery(
            &self.data_dir,
            self.db.as_deref(),
            self.date.as_deref(),
            self.no_discover,
            self.budget,
            from_id,
            to_id,
        )
        .map(|discovery| Box::new(discovery) as Box<dyn QueryDiscoveryPort + Send>)
    }

    fn verifier(&self) -> Option<Box<dyn StoppedVerifier + Send>> {
        None
    }
}

pub(crate) fn run_stats(args: StatsArgs) -> Result<()> {
    if let Some(date) = &args.date
        && !is_iso_date(date)
    {
        bail!("--date 需要 YYYY-MM-DD，收到 {date}");
    }
    let data =
        load_search_data(&args.data_dir, args.date.as_deref(), args.db.as_deref(), 4)?.timetable;
    let stats = StatsJson {
        data_version: data.data_version.clone(),
        service_date: data.service_date.clone(),
        windowed: data.windowed,
        window_start_date: data.window_start_date.clone(),
        as_of_date: data.as_of_date.clone(),
        snapshot_dates: data.snapshot_dates.clone(),
        trains: data.trains.len(),
        stations: data.stations.len(),
        cancelled: data.cancelled_count(),
        served_stations: data.served.len(),
        warnings: data.warnings.clone(),
    };
    if args.json {
        print_json(&stats)?;
    } else {
        println!(
            "数据版本 {} · 开行日期 {} · 车次 {} · 车站 {}（有车停靠 {}）· 停运 {}",
            stats.data_version,
            stats.service_date,
            stats.trains,
            stats.stations,
            stats.served_stations,
            stats.cancelled
        );
        if stats.windowed {
            println!(
                "日期窗口 {} · 数据取自 {} · 快照 {}",
                stats.window_start_date,
                stats.as_of_date,
                stats.snapshot_dates.join(", ")
            );
        }
        for warning in &stats.warnings {
            println!("警告：{warning}");
        }
    }
    Ok(())
}

pub(crate) fn run_direct(args: DirectArgs) -> Result<()> {
    if args.top == 0 || args.top > 200 {
        bail!("--top 需要在 1–200 之间");
    }
    if !(0..=14).contains(&args.max_arrival_days) {
        bail!("--max-arrival-days 需要在 0–14 之间");
    }
    validate_discovery_budget(args.discover_budget)?;
    if let Some(date) = &args.date
        && !is_iso_date(date)
    {
        bail!("--date 需要 YYYY-MM-DD，收到 {date}");
    }
    let ports = CliSearchPorts::new(
        &args.data_dir,
        args.db.as_deref(),
        args.date.as_deref(),
        args.no_discover,
        args.discover_budget,
    );
    let run = train_host::search_run::run(
        SearchRunRequest {
            data_dir: &args.data_dir,
            db: args.db.as_deref(),
            service_date: args.date.as_deref(),
            max_arrival_days: args.max_arrival_days,
            from: &args.from,
            to: &args.to,
            station_policy: StationPolicy::Required,
            discovery_budget: args.discover_budget,
            ports: Some(&ports),
            sync: None,
        },
        |loaded, _context| {
            Ok(SearchOptions {
                allowed_types: args.types.unwrap_or_else(default_types),
                depart_earliest: args.depart.unwrap_or(0),
                depart_latest: args.before.unwrap_or(1439),
                arrive_earliest: args.arrive_after.unwrap_or(0),
                arrive_latest: args.arrive_before.unwrap_or(1439),
                arrive_same_day: args.same_day,
                arrive_next_day: args.next_day,
                max_arrival_days: args.max_arrival_days,
                top_k: args.top,
                bed_rules: Some(loaded.seat_rules.clone()),
                exclude_no_hard_seat: args.exclude_no_hard_seat,
                exclude_all_soft_sleeper: args.exclude_all_soft_sleeper,
                ..SearchOptions::default()
            })
        },
        |data, options, context| {
            let from = resolve_station(data, context.from_name)
                .ok_or_else(|| anyhow::anyhow!("找不到出发站：{}", context.from_name))?;
            let to = resolve_station(data, context.to_name)
                .ok_or_else(|| anyhow::anyhow!("找不到目的站：{}", context.to_name))?;
            Ok(direct_search(data, from, to, options))
        },
    )?;
    let data = &run.data.timetable;
    let journeys = &run.outcome;
    let from = resolve_station(data, &run.from_name)
        .ok_or_else(|| anyhow::anyhow!("找不到出发站：{}", run.from_name))?;
    let to = resolve_station(data, &run.to_name)
        .ok_or_else(|| anyhow::anyhow!("找不到目的站：{}", run.to_name))?;
    let notice = &run.discovery_notice;
    if args.json {
        let output: Vec<JourneyJson> = journeys
            .iter()
            .map(|journey| journey_json(data, journey))
            .collect();
        print_json(&output)?;
        return Ok(());
    }

    if data.windowed {
        println!(
            "{} → {}：{} 条直达（日期窗口 {}，数据取自 {}）",
            data.station_name(from),
            data.station_name(to),
            journeys.len(),
            data.window_start_date,
            data.as_of_date
        );
    } else {
        println!(
            "{} → {}：{} 条直达",
            data.station_name(from),
            data.station_name(to),
            journeys.len()
        );
    }
    for (index, journey) in journeys.iter().enumerate() {
        let leg = &journey.legs[0];
        println!(
            "{}. {}  {} {} → {} {}  {}",
            index + 1,
            leg.code,
            format_hm(leg.dep_abs),
            data.station_name(leg.from_station),
            format_hm_with_day(leg.arr_abs, leg.dep_abs.div_euclid(1440)),
            data.station_name(leg.to_station),
            format_duration(journey.duration())
        );
    }
    if !notice.is_empty() {
        eprintln!("提示：{notice}");
    }
    Ok(())
}

fn journey_json(data: &Timetable, journey: &Journey) -> JourneyJson {
    JourneyJson {
        duration_minutes: journey.duration(),
        transfer_count: journey.transfer_count(),
        arrival_day_offset: journey.arrival_day_offset(),
        high_speed_legs: journey.high_speed_legs,
        legs: journey
            .legs
            .iter()
            .map(|leg| LegJson {
                train_id: leg.train_id,
                code: leg.code.clone(),
                from: data.station_name(leg.from_station).to_string(),
                to: data.station_name(leg.to_station).to_string(),
                depart: format_hm(leg.dep_abs),
                arrive: format_hm_with_day(leg.arr_abs, leg.dep_abs.div_euclid(1440)),
                depart_minutes: leg.dep_abs,
                arrive_minutes: leg.arr_abs,
                service_date: leg.service_date.clone(),
            })
            .collect(),
    }
}

fn resolve_station_list(data: &Timetable, names: &[String], label: &str) -> Result<Vec<usize>> {
    let mut ids = Vec::new();
    for name in names {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            continue;
        }
        let id = resolve_station(data, trimmed)
            .ok_or_else(|| anyhow::anyhow!("找不到{label}：{trimmed}"))?;
        ids.push(id);
    }
    Ok(ids)
}

pub(crate) fn run_multi(args: MultiArgs) -> Result<()> {
    if args.max_transfers > 3 {
        bail!("--max-transfers 需要在 0–3 之间");
    }
    if !(0..=240).contains(&args.min_transfer) {
        bail!("--min-transfer 需要在 0–240 之间");
    }
    if !(0..=240).contains(&args.slack) {
        bail!("--slack 需要在 0–240 之间");
    }
    if args.top == 0 || args.top > 200 {
        bail!("--top 需要在 1–200 之间");
    }
    if !(0..=14).contains(&args.max_arrival_days) {
        bail!("--max-arrival-days 需要在 0–14 之间");
    }
    validate_discovery_budget(args.discover_budget)?;
    let (beam_width, max_expanded_states, search_seconds) = match args.profile.as_str() {
        "desktop" => (4000, 5_000_000, 30),
        "mobile" => (1400, 2_000_000, 12),
        other => bail!("--profile 只能是 desktop 或 mobile，收到 {other}"),
    };
    if let Some(date) = &args.date
        && !is_iso_date(date)
    {
        bail!("--date 需要 YYYY-MM-DD，收到 {date}");
    }
    let ports = CliSearchPorts::new(
        &args.data_dir,
        args.db.as_deref(),
        args.date.as_deref(),
        args.no_discover,
        args.discover_budget,
    );
    let run = train_host::search_run::run(
        SearchRunRequest {
            data_dir: &args.data_dir,
            db: args.db.as_deref(),
            service_date: args.date.as_deref(),
            max_arrival_days: args.max_arrival_days,
            from: &args.from,
            to: &args.to,
            station_policy: StationPolicy::Required,
            discovery_budget: args.discover_budget,
            ports: Some(&ports),
            sync: None,
        },
        |loaded, context| {
            let from = context
                .initial_from
                .ok_or_else(|| anyhow::anyhow!("找不到出发站：{}", args.from.trim()))?;
            let to = context
                .initial_to
                .ok_or_else(|| anyhow::anyhow!("找不到目的站：{}", args.to.trim()))?;
            if from == to {
                bail!("出发站与目的站相同。");
            }
            let transfer_stations =
                resolve_station_list(&loaded.timetable, &args.transfer_station, "换乘站")?;
            let must_pass_stations =
                resolve_station_list(&loaded.timetable, &args.must_pass, "必经站")?;
            let transfer_station_set: HashSet<usize> = transfer_stations.iter().copied().collect();
            Ok(MultiOptions {
                max_transfers: args.max_transfers,
                min_transfers: args.max_transfers.min(3),
                min_transfer_minutes: (args.min_transfer - args.slack).max(1),
                max_total_minutes: if args.overnight { 48 * 60 } else { 24 * 60 },
                max_wait_minutes: if args.overnight { 12 * 60 } else { 240 },
                allow_overnight_transfer: args.overnight,
                top_k: args.top.max(1),
                beam_width,
                max_expanded_states,
                search_seconds,
                depart_earliest: args.depart.unwrap_or(0),
                depart_latest: args.before.unwrap_or(1439),
                arrive_earliest: args.arrive_after.unwrap_or(0),
                arrive_latest: args.arrive_before.unwrap_or(1439),
                arrive_same_day: args.same_day,
                arrive_next_day: args.next_day,
                max_arrival_days: args.max_arrival_days,
                allowed_types: args.types.unwrap_or_else(default_types),
                banned: args.ban,
                allow_same_city_transfer: true,
                include_same_city_at_start: args.same_city,
                restrict_transfers: !transfer_stations.is_empty(),
                transfer_stations: transfer_station_set,
                must_pass_stations,
                bed_rules: Some(loaded.seat_rules.clone()),
                exclude_no_hard_seat: args.exclude_no_hard_seat,
                exclude_all_soft_sleeper: args.exclude_all_soft_sleeper,
                ..MultiOptions::default()
            })
        },
        |data, options, context| {
            let from = context
                .initial_from
                .ok_or_else(|| anyhow::anyhow!("找不到出发站：{}", args.from.trim()))?;
            let to = context
                .initial_to
                .ok_or_else(|| anyhow::anyhow!("找不到目的站：{}", args.to.trim()))?;
            Ok(MultiTransferSearch::new(data).search(from, to, options))
        },
    )?;
    let data = &run.data.timetable;
    let result = &run.outcome;
    let notice = &run.discovery_notice;
    if args.json {
        let output = MultiJson {
            from: run.from_name.clone(),
            to: run.to_name.clone(),
            data_version: data.data_version.clone(),
            data_date: data.service_date.clone(),
            data_dir: args.data_dir.display().to_string(),
            truncated: result.truncated,
            stats: result.stats.clone(),
            count: result.journeys.len(),
            plans: result
                .journeys
                .iter()
                .map(|journey| plan_json(data, journey))
                .collect(),
        };
        print_json(&output)?;
        return Ok(());
    }

    println!(
        "{} → {}：{} 条多换乘方案（最多换乘 {} 次）",
        run.from_name,
        run.to_name,
        result.journeys.len(),
        args.max_transfers
    );
    println!("{}", result.stats);
    print_plan_lines(data, &result.journeys);
    if !notice.is_empty() {
        eprintln!("提示：{notice}");
    }
    Ok(())
}

pub(crate) fn run_split(args: SplitArgs) -> Result<()> {
    if args.max_transfers > 3 {
        bail!("--max-transfers 需要在 0–3 之间");
    }
    if !(0..=240).contains(&args.min_transfer) {
        bail!("--min-transfer 需要在 0–240 之间");
    }
    if !(0..=240).contains(&args.slack) {
        bail!("--slack 需要在 0–240 之间");
    }
    if args.top == 0 || args.top > 200 {
        bail!("--top 需要在 1–200 之间");
    }
    if !(0..=14).contains(&args.max_arrival_days) {
        bail!("--max-arrival-days 需要在 0–14 之间");
    }
    validate_discovery_budget(args.discover_budget)?;
    let max_labels = match args.profile.as_str() {
        "desktop" => 12,
        "mobile" => 10,
        other => bail!("--profile 只能是 desktop 或 mobile，收到 {other}"),
    };
    if let Some(date) = &args.date
        && !is_iso_date(date)
    {
        bail!("--date 需要 YYYY-MM-DD，收到 {date}");
    }
    let ports = CliSearchPorts::new(
        &args.data_dir,
        args.db.as_deref(),
        args.date.as_deref(),
        args.no_discover,
        args.discover_budget,
    );
    let run = train_host::search_run::run(
        SearchRunRequest {
            data_dir: &args.data_dir,
            db: args.db.as_deref(),
            service_date: args.date.as_deref(),
            max_arrival_days: args.max_arrival_days,
            from: &args.from,
            to: &args.to,
            station_policy: StationPolicy::Required,
            discovery_budget: args.discover_budget,
            ports: Some(&ports),
            sync: None,
        },
        |loaded, context| {
            let from = context
                .initial_from
                .ok_or_else(|| anyhow::anyhow!("找不到出发站：{}", args.from.trim()))?;
            let to = context
                .initial_to
                .ok_or_else(|| anyhow::anyhow!("找不到目的站：{}", args.to.trim()))?;
            if from == to {
                bail!("出发站与目的站相同。");
            }
            let transfer_stations =
                resolve_station_list(&loaded.timetable, &args.transfer_station, "换乘站")?;
            let must_pass_stations =
                resolve_station_list(&loaded.timetable, &args.must_pass, "必经站")?;
            Ok(SplitOptions {
                max_transfers: args.max_transfers,
                sub_max_transfers: args.max_transfers,
                min_transfer_minutes: (args.min_transfer - args.slack).max(1),
                top_k: args.top.max(1),
                depart_earliest: args.depart.unwrap_or(0),
                depart_latest: args.before.unwrap_or(1439),
                max_arrival_days: args.max_arrival_days,
                allowed_types: args.types.unwrap_or_else(default_types),
                banned: args.ban,
                restrict_transfers: !transfer_stations.is_empty(),
                transfer_stations: transfer_stations.iter().copied().collect(),
                must_pass_stations,
                bed_rules: Some(loaded.seat_rules.clone()),
                exclude_no_hard_seat: args.exclude_no_hard_seat,
                exclude_all_soft_sleeper: args.exclude_all_soft_sleeper,
                max_labels,
                ..SplitOptions::default()
            })
        },
        |data, options, context| {
            let from = context
                .initial_from
                .ok_or_else(|| anyhow::anyhow!("找不到出发站：{}", args.from.trim()))?;
            let to = context
                .initial_to
                .ok_or_else(|| anyhow::anyhow!("找不到目的站：{}", args.to.trim()))?;
            Ok(SegmentSplitSearch::new(data).search(from, to, options))
        },
    )?;
    let data = &run.data.timetable;
    let result = &run.outcome;
    let notice = &run.discovery_notice;
    if args.json {
        let output = SplitJson {
            from: run.from_name.clone(),
            to: run.to_name.clone(),
            data_version: data.data_version.clone(),
            data_date: data.service_date.clone(),
            data_dir: args.data_dir.display().to_string(),
            stats: result.stats.clone(),
            count: result.journeys.len(),
            plans: result
                .journeys
                .iter()
                .map(|journey| plan_json(data, journey))
                .collect(),
        };
        print_json(&output)?;
        return Ok(());
    }

    println!(
        "{} → {}：{} 条拆段方案（最多换乘 {} 次）",
        run.from_name,
        run.to_name,
        result.journeys.len(),
        args.max_transfers
    );
    println!("{}", result.stats);
    print_plan_lines(data, &result.journeys);
    if !notice.is_empty() {
        eprintln!("提示：{notice}");
    }
    Ok(())
}

fn print_plan_lines(data: &Timetable, journeys: &[Journey]) {
    for (index, journey) in journeys.iter().enumerate() {
        println!("{}. {}", index + 1, plan_text(data, journey));
    }
}

fn plan_text(data: &Timetable, journey: &Journey) -> String {
    let mut parts = Vec::new();
    for item in &journey.sequence {
        match item {
            train_core::SequenceItem::Leg(leg) => parts.push(format!(
                "{} {} {} → {} {}",
                leg.code,
                data.station_name(leg.from_station),
                format_hm(leg.dep_abs),
                data.station_name(leg.to_station),
                format_hm_with_day(leg.arr_abs, leg.dep_abs.div_euclid(1440))
            )),
            train_core::SequenceItem::City(leg) => parts.push(format!(
                "同城 {} → {}（{} 分钟）",
                data.station_name(leg.from_station),
                data.station_name(leg.to_station),
                leg.minutes
            )),
        }
    }
    format!(
        "{}（换乘 {} 次，{}，高铁 {} 段）",
        parts.join("；"),
        journey.transfer_count(),
        format_duration(journey.duration()),
        journey.high_speed_legs
    )
}

pub(super) fn plan_json(data: &Timetable, journey: &Journey) -> MultiJourneyJson {
    MultiJourneyJson {
        duration_minutes: journey.duration(),
        transfer_count: journey.transfer_count(),
        arrival_day_offset: journey.arrival_day_offset(),
        high_speed_legs: journey.high_speed_legs,
        legs: journey
            .legs
            .iter()
            .map(|leg| LegJson {
                train_id: leg.train_id,
                code: leg.code.clone(),
                from: data.station_name(leg.from_station).to_string(),
                to: data.station_name(leg.to_station).to_string(),
                depart: format_hm(leg.dep_abs),
                arrive: format_hm_with_day(leg.arr_abs, leg.dep_abs.div_euclid(1440)),
                depart_minutes: leg.dep_abs,
                arrive_minutes: leg.arr_abs,
                service_date: leg.service_date.clone(),
            })
            .collect(),
        city_legs: journey
            .city_legs
            .iter()
            .map(|leg| CityLegJson {
                from: data.station_name(leg.from_station).to_string(),
                to: data.station_name(leg.to_station).to_string(),
                minutes: leg.minutes,
                start_minutes: leg.start_abs,
                end_minutes: leg.end_abs,
            })
            .collect(),
    }
}
