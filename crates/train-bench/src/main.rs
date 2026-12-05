use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clap::Parser;
use serde::{Deserialize, Serialize};
use train_core::{
    SearchOptions, SearchRequest, SearchResult, SearchSetExecution, SearchSetReport,
    resolve_station, search_max_workers, search_set_with_report,
};
use train_host::data::{
    filter_city_index, load_city_index, load_search_data, resolve_snapshot_cache_dir,
};

mod alloc;

#[cfg(feature = "alloc-stats")]
#[global_allocator]
static ALLOCATOR: alloc::CountingAllocator = alloc::CountingAllocator;

const DEFAULT_CASES: [&str; 3] = ["S1", "S7", "S9"];
const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Parser)]
#[command(
    name = "yizhuan-bench",
    version,
    about = "驿转核心候选集合搜索的离线性能基准"
)]
struct Args {
    /// 时刻表目录；默认仓库种子数据
    #[arg(long, default_value = "data/base")]
    data_dir: PathBuf,
    /// 乘车日期；不填则使用单份种子时刻表
    #[arg(long)]
    date: Option<String>,
    /// 快照数据库；默认按数据目录规则解析
    #[arg(long)]
    db: Option<PathBuf>,
    /// 12306 城市索引缓存目录；默认本机缓存
    #[arg(long)]
    cache_dir: Option<PathBuf>,
    /// 场景定义文件
    #[arg(long, default_value = "docs/scenarios/rail-travel-scenarios.json")]
    scenarios: PathBuf,
    /// 只跑指定场景；可重复，默认 S1 / S7 / S9
    #[arg(long = "case")]
    cases: Vec<String>,
    /// 正式采样次数
    #[arg(long, default_value_t = 1)]
    repeat: usize,
    /// 正式采样前的预热次数
    #[arg(long, default_value_t = 0)]
    warmup: usize,
    /// 额外跑一遍串行，记录每个起点的耗时
    #[arg(long)]
    serial_trace: bool,
    /// 写入机器可读 JSON
    #[arg(long)]
    json: Option<PathBuf>,
    /// 与旧报告比较中位数
    #[arg(long)]
    baseline: Option<PathBuf>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Scenario {
    id: String,
    intent: String,
    from: String,
    to: String,
    #[serde(default)]
    from_candidates: Option<Vec<String>>,
    #[serde(default)]
    to_candidates: Option<Vec<String>>,
    #[serde(default)]
    mode: Option<String>,
    options: serde_json::Value,
}

#[derive(Debug, Deserialize)]
struct ScenarioFile {
    scenarios: Vec<Scenario>,
}

struct PreparedCase {
    scenario: Scenario,
    options: SearchOptions,
    origins: Vec<usize>,
    destinations: Vec<usize>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BenchReport {
    schema_version: u32,
    generated_at: String,
    tool_version: String,
    data: DataInfo,
    environment: EnvironmentInfo,
    cases: Vec<CaseReport>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DataInfo {
    dir: String,
    date: Option<String>,
    windowed: bool,
    trains: usize,
    stations: usize,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EnvironmentInfo {
    os: String,
    arch: String,
    logical_cpus: usize,
    max_workers: usize,
    #[serde(default)]
    build: String,
    #[serde(default = "default_true")]
    alloc_stats: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CaseReport {
    id: String,
    intent: String,
    from: String,
    to: String,
    origin_names: Vec<String>,
    destination_names: Vec<String>,
    runs: Vec<RunReport>,
    summary: RunSummary,
    serial: Option<SerialReport>,
    speedup: Option<f64>,
    consistent: bool,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct RunReport {
    wall_ms: f64,
    #[serde(default)]
    expand_ms: f64,
    #[serde(default)]
    assemble_ms: f64,
    peak_alloc_bytes: usize,
    journeys: usize,
    stats: String,
    result_hash: String,
    origins: Vec<OriginReport>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct OriginReport {
    station_id: usize,
    station: String,
    elapsed_ms: f64,
    #[serde(default)]
    expand_ms: f64,
    #[serde(default)]
    assemble_ms: f64,
    candidates: usize,
    journeys: usize,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct SerialReport {
    wall_ms: f64,
    #[serde(default)]
    expand_ms: f64,
    #[serde(default)]
    assemble_ms: f64,
    peak_alloc_bytes: usize,
    sum_origin_ms: f64,
    origins: Vec<OriginReport>,
    journeys: usize,
    stats: String,
    result_hash: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct RunSummary {
    min_ms: f64,
    median_ms: f64,
    p95_ms: f64,
    max_ms: f64,
    mean_ms: f64,
    stdev_ms: f64,
    #[serde(default)]
    expand_ms: f64,
    #[serde(default)]
    assemble_ms: f64,
    peak_alloc_bytes: usize,
    journeys: usize,
    stats: String,
    result_hash: String,
}

fn main() -> Result<()> {
    let args = Args::parse();
    if args.repeat == 0 {
        bail!("--repeat 至少为 1");
    }
    let scenarios = read_scenarios(&args.scenarios)?;
    let requested: Vec<String> = if args.cases.is_empty() {
        DEFAULT_CASES.iter().map(|id| id.to_string()).collect()
    } else {
        args.cases.clone()
    };
    let selected = select_scenarios(scenarios, &requested)?;
    let parsed: Vec<(Scenario, SearchRequest)> = selected
        .into_iter()
        .map(|scenario| {
            let request = SearchRequest::from_json(&scenario.options)
                .map_err(|error| anyhow::anyhow!("{}: {error}", scenario.id))?;
            if let Some(mode) = scenario.mode.as_deref()
                && mode != "normal"
            {
                bail!("{}: 基准只支持 normal 模式，收到 {mode}", scenario.id);
            }
            Ok((scenario, request))
        })
        .collect::<Result<_>>()?;
    let max_arrival_days = parsed
        .iter()
        .map(|(_, request)| request.max_arrival_days)
        .max()
        .unwrap_or(4);
    let loaded = load_search_data(
        &args.data_dir,
        args.date.as_deref(),
        args.db.as_deref(),
        max_arrival_days,
    )
    .with_context(|| format!("加载数据失败：{}", args.data_dir.display()))?;
    let known: HashSet<String> = loaded
        .timetable
        .stations
        .iter()
        .map(|station| station.name.clone())
        .collect();
    let cache_dir = resolve_snapshot_cache_dir(args.cache_dir.as_deref());
    let city_index = filter_city_index(load_city_index(&cache_dir), &known);

    let mut prepared = Vec::with_capacity(parsed.len());
    for (scenario, request) in parsed {
        let origins = candidate_ids(
            &loaded.timetable,
            &city_index,
            &scenario.from,
            scenario.from_candidates.as_deref(),
        )?;
        let destinations = candidate_ids(
            &loaded.timetable,
            &city_index,
            &scenario.to,
            scenario.to_candidates.as_deref(),
        )?;
        let mut options = request
            .resolve(&loaded.timetable)
            .map_err(|error| anyhow::anyhow!("{}: {error}", scenario.id))?;
        options.bed_rules = Some(loaded.seat_rules.clone());
        prepared.push(PreparedCase {
            scenario,
            options,
            origins,
            destinations,
        });
    }

    let mut cases = Vec::with_capacity(prepared.len());
    for case in prepared {
        cases.push(run_case(
            &loaded.timetable,
            case,
            args.repeat,
            args.warmup,
            args.serial_trace,
        )?);
    }

    let report = BenchReport {
        schema_version: SCHEMA_VERSION,
        generated_at: jiff::Timestamp::now().to_string(),
        tool_version: env!("CARGO_PKG_VERSION").to_string(),
        data: DataInfo {
            dir: args.data_dir.display().to_string(),
            date: args.date,
            windowed: loaded.timetable.windowed,
            trains: loaded.timetable.trains.len(),
            stations: loaded.timetable.stations.len(),
        },
        environment: EnvironmentInfo {
            os: std::env::consts::OS.to_string(),
            arch: std::env::consts::ARCH.to_string(),
            logical_cpus: std::thread::available_parallelism()
                .map(|value| value.get())
                .unwrap_or(1),
            max_workers: search_max_workers(),
            build: if cfg!(debug_assertions) {
                "debug".to_string()
            } else {
                "release".to_string()
            },
            alloc_stats: cfg!(feature = "alloc-stats"),
        },
        cases,
    };

    print_report(&report, args.baseline.as_deref())?;
    if let Some(path) = args.json {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).with_context(|| format!("创建目录 {}", parent.display()))?;
        }
        let text = serde_json::to_string_pretty(&report)?;
        fs::write(&path, text).with_context(|| format!("写入 {}", path.display()))?;
        println!("\nJSON: {}", path.display());
    }
    Ok(())
}

fn read_scenarios(path: &Path) -> Result<ScenarioFile> {
    let text =
        fs::read_to_string(path).with_context(|| format!("读取场景文件 {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("解析场景文件 {}", path.display()))
}

fn select_scenarios(file: ScenarioFile, requested: &[String]) -> Result<Vec<Scenario>> {
    let mut selected = Vec::with_capacity(requested.len());
    for id in requested {
        let Some(scenario) = file.scenarios.iter().find(|scenario| &scenario.id == id) else {
            bail!("场景文件里没有 {id}");
        };
        selected.push(scenario.clone());
    }
    Ok(selected)
}

fn candidate_ids(
    data: &train_core::Timetable,
    city_index: &std::collections::BTreeMap<String, Vec<String>>,
    primary: &str,
    explicit: Option<&[String]>,
) -> Result<Vec<usize>> {
    let owned;
    let names: &[String] = match explicit {
        Some(names) => names,
        None => {
            owned = [primary.to_string()];
            &owned
        }
    };
    let mut ids = Vec::new();
    for raw in names {
        let name = raw.trim();
        if name.is_empty() {
            bail!("候选名称不能为空");
        }
        let mut matched = false;
        if let Some(stations) = city_index.get(name) {
            for station in stations {
                if let Some(id) = resolve_station(data, station)
                    && !ids.contains(&id)
                {
                    ids.push(id);
                }
            }
            matched = true;
        }
        if !matched {
            let id = resolve_station(data, name)
                .ok_or_else(|| anyhow::anyhow!("找不到车站或城市：{name}"))?;
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    if ids.is_empty() {
        bail!("候选没有解析出任何车站");
    }
    Ok(ids)
}

fn run_case(
    data: &train_core::Timetable,
    case: PreparedCase,
    repeat: usize,
    warmup: usize,
    serial_trace: bool,
) -> Result<CaseReport> {
    for _ in 0..warmup {
        let _ = run_once(data, &case, SearchSetExecution::Parallel);
    }
    let mut runs = Vec::with_capacity(repeat);
    for _ in 0..repeat {
        runs.push(run_once(data, &case, SearchSetExecution::Parallel));
    }
    let serial = if serial_trace {
        Some(run_serial(data, &case))
    } else {
        None
    };
    let summary = summarize(&runs)?;
    let consistent = serial
        .as_ref()
        .map(|serial| serial.result_hash == summary.result_hash)
        .unwrap_or(true);
    if !consistent {
        bail!("{}: 串行与并行结果指纹不一致", case.scenario.id);
    }
    let speedup = serial
        .as_ref()
        .filter(|_| summary.median_ms > 0.0)
        .map(|serial| serial.wall_ms / summary.median_ms);
    Ok(CaseReport {
        id: case.scenario.id.clone(),
        intent: case.scenario.intent.clone(),
        from: case.scenario.from.clone(),
        to: case.scenario.to.clone(),
        origin_names: station_names(data, &case.origins),
        destination_names: station_names(data, &case.destinations),
        runs,
        summary,
        serial,
        speedup,
        consistent,
    })
}

fn run_once(
    data: &train_core::Timetable,
    case: &PreparedCase,
    execution: SearchSetExecution,
) -> RunReport {
    alloc::reset_peak();
    let started = Instant::now();
    let report = search_set_with_report(
        data,
        &case.origins,
        &case.destinations,
        &case.options,
        execution,
    );
    let wall = started.elapsed();
    let peak = alloc::peak_bytes();
    run_report(data, report, wall, peak)
}

fn run_serial(data: &train_core::Timetable, case: &PreparedCase) -> SerialReport {
    alloc::reset_peak();
    let started = Instant::now();
    let report = search_set_with_report(
        data,
        &case.origins,
        &case.destinations,
        &case.options,
        SearchSetExecution::Serial,
    );
    let wall = started.elapsed();
    let peak = alloc::peak_bytes();
    let origin_reports = origin_reports(data, &report);
    let sum_origin_ms = origin_reports.iter().map(|origin| origin.elapsed_ms).sum();
    let expand_ms: f64 = origin_reports.iter().map(|origin| origin.expand_ms).sum();
    let assemble_ms: f64 = origin_reports.iter().map(|origin| origin.assemble_ms).sum();
    SerialReport {
        wall_ms: millis(wall),
        expand_ms: round3(expand_ms),
        assemble_ms: round3(assemble_ms),
        peak_alloc_bytes: peak,
        sum_origin_ms: round3(sum_origin_ms),
        origins: origin_reports,
        journeys: report.result.journeys.len(),
        stats: report.result.stats.clone(),
        result_hash: result_hash(&report.result),
    }
}

fn run_report(
    data: &train_core::Timetable,
    report: SearchSetReport,
    wall: Duration,
    peak: usize,
) -> RunReport {
    let origins = origin_reports(data, &report);
    let result = report.result;
    let expand_ms: f64 = origins.iter().map(|origin| origin.expand_ms).sum();
    let assemble_ms: f64 = origins.iter().map(|origin| origin.assemble_ms).sum();
    RunReport {
        wall_ms: millis(wall),
        expand_ms: round3(expand_ms),
        assemble_ms: round3(assemble_ms),
        peak_alloc_bytes: peak,
        journeys: result.journeys.len(),
        stats: result.stats.clone(),
        result_hash: result_hash(&result),
        origins,
    }
}

fn origin_reports(data: &train_core::Timetable, report: &SearchSetReport) -> Vec<OriginReport> {
    report
        .origins
        .iter()
        .map(|origin| OriginReport {
            station_id: origin.origin,
            station: data
                .stations
                .get(origin.origin)
                .map(|station| station.name.clone())
                .unwrap_or_else(|| format!("#{}", origin.origin)),
            elapsed_ms: millis(origin.elapsed),
            expand_ms: millis(origin.expand),
            assemble_ms: millis(origin.assemble),
            candidates: origin.candidates,
            journeys: origin.journeys,
        })
        .collect()
}

fn station_names(data: &train_core::Timetable, ids: &[usize]) -> Vec<String> {
    ids.iter()
        .map(|&id| {
            data.stations
                .get(id)
                .map(|station| station.name.clone())
                .unwrap_or_else(|| format!("#{id}"))
        })
        .collect()
}

fn summarize(runs: &[RunReport]) -> Result<RunSummary> {
    let Some(first) = runs.first() else {
        bail!("没有采样");
    };
    let mut walls: Vec<f64> = runs.iter().map(|run| run.wall_ms).collect();
    walls.sort_by(f64::total_cmp);
    let mut expands: Vec<f64> = runs.iter().map(|run| run.expand_ms).collect();
    expands.sort_by(f64::total_cmp);
    let mut assembles: Vec<f64> = runs.iter().map(|run| run.assemble_ms).collect();
    assembles.sort_by(f64::total_cmp);
    let mean = walls.iter().sum::<f64>() / walls.len() as f64;
    let variance = walls
        .iter()
        .map(|value| (value - mean).powi(2))
        .sum::<f64>()
        / walls.len() as f64;
    let median_wall = median(&walls);
    let p95_index = ((walls.len() as f64 * 0.95).ceil() as usize)
        .saturating_sub(1)
        .min(walls.len() - 1);
    Ok(RunSummary {
        min_ms: round3(walls[0]),
        median_ms: round3(median_wall),
        p95_ms: round3(walls[p95_index]),
        max_ms: round3(*walls.last().unwrap_or(&walls[0])),
        mean_ms: round3(mean),
        stdev_ms: round3(variance.sqrt()),
        expand_ms: round3(median(&expands)),
        assemble_ms: round3(median(&assembles)),
        peak_alloc_bytes: runs
            .iter()
            .map(|run| run.peak_alloc_bytes)
            .max()
            .unwrap_or(0),
        journeys: first.journeys,
        stats: first.stats.clone(),
        result_hash: first.result_hash.clone(),
    })
}

fn result_hash(result: &SearchResult) -> String {
    let mut hash = 0xcbf29ce484222325u64;
    let mut feed = |bytes: &[u8]| {
        for byte in bytes {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x100000001b3);
        }
    };
    feed(result.stats.as_bytes());
    for journey in &result.journeys {
        feed(journey.signature().as_bytes());
    }
    format!("{hash:016x}")
}

fn median(sorted: &[f64]) -> f64 {
    if sorted.len().is_multiple_of(2) {
        (sorted[sorted.len() / 2 - 1] + sorted[sorted.len() / 2]) / 2.0
    } else {
        sorted[sorted.len() / 2]
    }
}

fn millis(duration: Duration) -> f64 {
    round3(duration.as_secs_f64() * 1000.0)
}

fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

fn print_report(report: &BenchReport, baseline_path: Option<&Path>) -> Result<()> {
    let baseline = baseline_path.map(read_baseline).transpose()?;
    println!(
        "数据：{} 车次 / {} 站；日期 {}；CPU {}；最大线程 {}",
        report.data.trains,
        report.data.stations,
        report.data.date.as_deref().unwrap_or("种子数据"),
        report.environment.logical_cpus,
        report.environment.max_workers,
    );
    println!(
        "构建：{}；堆统计：{}",
        report.environment.build,
        if report.environment.alloc_stats {
            "开"
        } else {
            "关"
        }
    );
    println!(
        "\n{:<4} {:>7} {:>9} {:>9} {:>8} {:>10} {:>8} {:>5}",
        "case", "origins", "parallel", "serial", "speedup", "peak-heap", "result", "ok"
    );
    for case in &report.cases {
        let serial = case
            .serial
            .as_ref()
            .map(|serial| format!("{:.1}", serial.wall_ms))
            .unwrap_or_else(|| "-".to_string());
        let speedup = case
            .speedup
            .map(|value| format!("{value:.2}x"))
            .unwrap_or_else(|| "-".to_string());
        let delta = baseline
            .as_ref()
            .and_then(|baseline| baseline.cases.iter().find(|old| old.id == case.id))
            .map(|old| {
                let change = (case.summary.median_ms - old.summary.median_ms)
                    / old.summary.median_ms
                    * 100.0;
                format!(" Δ{change:+.1}%")
            })
            .unwrap_or_default();
        println!(
            "{:<4} {:>7} {:>9} {:>9} {:>8} {:>10} {:>8} {:>5}{delta}",
            case.id,
            case.origin_names.len(),
            format!("{:.1}{delta}", case.summary.median_ms),
            serial,
            speedup,
            if report.environment.alloc_stats {
                format_bytes(case.summary.peak_alloc_bytes)
            } else {
                "-".to_string()
            },
            case.summary.result_hash,
            if case.consistent { "yes" } else { "NO" },
        );
        println!(
            "     phases expand {:.1} ms / assemble {:.1} ms（逐起点求和，中位次）",
            case.summary.expand_ms, case.summary.assemble_ms
        );
        if let Some(serial) = &case.serial {
            println!(
                "     serial phases expand {:.1} ms / assemble {:.1} ms",
                serial.expand_ms, serial.assemble_ms
            );
            let slowest = serial
                .origins
                .iter()
                .max_by(|left, right| left.elapsed_ms.total_cmp(&right.elapsed_ms));
            if let Some(slowest) = slowest {
                println!(
                    "     serial-sum {:.1} ms；最慢起点 {} {:.1} ms（{:.0}%）",
                    serial.sum_origin_ms,
                    slowest.station,
                    slowest.elapsed_ms,
                    if serial.sum_origin_ms > 0.0 {
                        slowest.elapsed_ms / serial.sum_origin_ms * 100.0
                    } else {
                        0.0
                    }
                );
            }
        }
    }
    Ok(())
}

fn read_baseline(path: &Path) -> Result<BenchReport> {
    let text = fs::read_to_string(path).with_context(|| format!("读取 {}", path.display()))?;
    let baseline: BenchReport =
        serde_json::from_str(&text).with_context(|| format!("解析 {}", path.display()))?;
    if baseline.schema_version != SCHEMA_VERSION {
        bail!(
            "{}: 报告 schema 版本 {}，当前支持 {}",
            path.display(),
            baseline.schema_version,
            SCHEMA_VERSION
        );
    }
    Ok(baseline)
}

fn format_bytes(bytes: usize) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}
