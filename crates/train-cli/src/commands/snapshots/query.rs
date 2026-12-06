use std::collections::{HashMap, HashSet};
use std::process::ExitCode;

use anyhow::{Result, bail};
use train_core::service_calendar::base_code;
use train_core::{
    DISCOVERY_AUDIT_SOURCE, DiscoverWindowOptions, RunStatus, TrainIdentityRecord,
    TrainStopSyncAction, TrainStopSyncOptions, add_days_iso, discover_window_trains,
    format_hm_with_day, is_iso_date, snapshot_window, sync_train_stops,
};
use train_host::data::{
    current_local_date, resolve_read_data_dir, resolve_snapshot_cache_dir,
    resolve_writable_data_dir,
};
use train_host::data_source::load_cached_origins;
use train_host::service_status::NetworkStoppedVerifier;
use train_host::snapshots::{
    DiscoveryAuditRecord, DiscoveryPlanEffectRecord, DiscoveryStatsFilter,
    SqliteDiscoveryStatsStore, SqliteIdentityStore, SqliteJsonCache, SqliteSnapshotLedger,
    SqliteStationDepartureStore, StationDepartureRow, resolve_snapshot_db,
};
use train_host::{station_board, train_identity, train_stops};

use super::ledger::print_snapshot_plan;
use super::shared::import_station_codes_from_runtime;
use crate::args::{
    SnapshotDiscoverArgs, SnapshotDiscoveryStatsArgs, SnapshotIdentityArgs, SnapshotPlanArgs,
    SnapshotStationArgs, SnapshotStatusArgs, SnapshotTrainArgs,
};
use crate::output::{
    DiscoverJson, DiscoveryAuditJson, DiscoveryAuditSummaryJson, DiscoveryPlanEffectJson,
    DiscoveryPlanEffectRowJson, DiscoveryPlanEffectSummaryJson, DiscoverySkipJson,
    DiscoveryStatsJson, SnapshotIdentityJson, SnapshotStatusJson, SnapshotStatusTrainJson,
    StationDepartureJson, StationQueryJson, TrainStopSyncJson, print_json,
};

pub(super) fn run_snapshot_plan(args: SnapshotPlanArgs) -> Result<()> {
    if !is_iso_date(&args.date) {
        bail!("--date 需要 YYYY-MM-DD，收到 {}", args.date);
    }
    if !(0..=5).contains(&args.days) {
        bail!("--days 需要在 0–5 之间");
    }
    if !(1..=1440).contains(&args.ttl) {
        bail!("--ttl 需要在 1–1440 分钟之间");
    }
    let db_path = resolve_snapshot_db(&args.data_dir, args.db.as_deref());
    let ledger = SqliteSnapshotLedger::open(&db_path)?;
    let window = snapshot_window(&args.date, args.days);
    let now_ms = jiff::Timestamp::now().as_millisecond();
    let entries = ledger.plan_entries(&window, now_ms, args.ttl * 60 * 1000)?;
    print_snapshot_plan(&db_path, &window, &entries, args.json)
}

pub(super) fn run_snapshot_train(args: SnapshotTrainArgs) -> Result<ExitCode> {
    if !is_iso_date(&args.date) {
        bail!("--date 需要 YYYY-MM-DD，收到 {}", args.date);
    }
    let require_sequence = match (args.from.as_deref(), args.to.as_deref()) {
        (Some(from), Some(to)) => Some((from, to)),
        (None, None) => None,
        _ => bail!("--from 与 --to 需要同时提供"),
    };
    let db_path = resolve_snapshot_db(&args.data_dir, args.db.as_deref());
    let mut ledger = SqliteSnapshotLedger::open(&db_path)?;
    let now_ms = jiff::Timestamp::now().as_millisecond();
    let origins = load_cached_origins(&args.data_dir).unwrap_or_else(|error| {
        eprintln!("读取在线入口失败，停站查询将不访问 12306：{error}");
        Default::default()
    });
    let result = sync_train_stops(
        &TrainStopSyncOptions {
            service_date: &args.date,
            train_code: &args.train,
            train_no: args.train_no.as_deref(),
            source: "12306",
            source_priority: 100,
            now_ms,
            require_sequence,
            defer_index: false,
        },
        &mut ledger,
        |train_no: &str, service_date: &str| {
            train_stops::fetch_train_stops(&origins, train_no, service_date)
        },
    )
    .map_err(anyhow::Error::msg)?;

    if args.json {
        print_json(&TrainStopSyncJson {
            service_date: result.service_date.clone(),
            train_code: result.train_code.clone(),
            train_no: result.train_no.clone(),
            action: result.action.as_str().to_string(),
            stops: result.stops,
            revision: result.revision,
            reason: result.reason.clone(),
        })?;
    } else {
        println!("车次：{}（{}）", result.train_code, result.service_date);
        println!(
            "train_no：{}",
            if result.train_no.is_empty() {
                "—"
            } else {
                &result.train_no
            }
        );
        println!(
            "动作：{}；停站：{}；覆盖 revision：{}",
            result.action.as_str(),
            result.stops,
            result.revision
        );
        if !result.reason.is_empty() {
            println!("说明：{}", result.reason);
        }
    }

    Ok(match result.action {
        TrainStopSyncAction::Failed | TrainStopSyncAction::Skipped => ExitCode::FAILURE,
        TrainStopSyncAction::Created
        | TrainStopSyncAction::Updated
        | TrainStopSyncAction::Unchanged => ExitCode::SUCCESS,
    })
}

pub(super) fn run_snapshot_identity(args: SnapshotIdentityArgs) -> Result<ExitCode> {
    if !is_iso_date(&args.date) {
        bail!("--date 需要 YYYY-MM-DD，收到 {}", args.date);
    }
    let data_dir = resolve_writable_data_dir(args.data_dir.as_deref())?;
    let db_path = resolve_snapshot_db(&data_dir, args.db.as_deref());
    let cache_dir = resolve_snapshot_cache_dir(args.cache_dir.as_deref());
    let store = SqliteIdentityStore::open(&db_path)?;
    let now_ms = jiff::Timestamp::now().as_millisecond();
    let origins = load_cached_origins(&data_dir).unwrap_or_else(|error| {
        eprintln!("读取在线入口失败，车次身份补全将跳过 12306 搜索：{error}");
        Default::default()
    });

    let station_codes = import_station_codes_from_runtime(&store, &cache_dir, now_ms)?;
    let linked_statuses = store.link_statuses(&args.date)?;
    let codes = store.status_codes(&args.date, 2000)?;
    let existing = store.read_many_trains(&codes, &args.date)?;
    let missing: Vec<String> = codes
        .iter()
        .filter(|code| !existing.contains(*code))
        .cloned()
        .collect();
    let found = if missing.is_empty() || args.budget == 0 {
        HashMap::new()
    } else {
        train_identity::fetch_train_numbers(
            &origins,
            &missing,
            &args.date,
            args.budget,
            &mut |line| {
                eprintln!("[identity] {line}");
            },
        )
    };
    if !found.is_empty() {
        let revision = store.snapshot_revision(&args.date)?;
        let checked_at = jiff::Timestamp::now().as_millisecond();
        let records: Vec<TrainIdentityRecord> = found
            .iter()
            .map(|(train_code, train_no)| {
                let mut record = TrainIdentityRecord::new(
                    train_code,
                    &args.date,
                    train_no,
                    checked_at,
                    "12306-search",
                );
                record.snapshot_revision = Some(revision);
                record
            })
            .collect();
        store.write_trains(&records)?;
    }

    let verified_trains = codes.len();
    let identified_before = existing.len();
    let identified_after = store.train_count(&args.date)?;
    let missing_count = missing.len().saturating_sub(found.len());
    if args.json {
        print_json(&SnapshotIdentityJson {
            data_dir: data_dir.display().to_string(),
            db: db_path.display().to_string(),
            service_date: args.date.clone(),
            budget: args.budget,
            station_codes,
            verified_trains,
            identified_before,
            found: found.len(),
            identified_after,
            linked_statuses,
            missing: missing_count,
        })?;
    } else {
        println!("服务日：{}", args.date);
        println!("站名电报码：导入 {station_codes} 个");
        println!("已核验车次：{verified_trains}");
        println!(
            "已有车次身份：{identified_before}；本次补到：{}；当前共：{identified_after}；回填状态：{linked_statuses}；仍缺：{missing_count}",
            found.len()
        );
    }
    Ok(ExitCode::SUCCESS)
}

pub(super) fn run_snapshot_station(args: SnapshotStationArgs) -> Result<ExitCode> {
    let today = current_local_date();
    let from = args
        .from
        .clone()
        .unwrap_or_else(|| add_days_iso(&today, -2));
    let to = args.to.clone().unwrap_or_else(|| add_days_iso(&today, 7));
    if !is_iso_date(&from) || !is_iso_date(&to) || from > to {
        bail!("--from / --to 需要 YYYY-MM-DD，且 from 不能晚于 to");
    }
    let data_dir = resolve_read_data_dir(args.data_dir.as_deref())?;
    let db_path = resolve_snapshot_db(&data_dir, args.db.as_deref());
    let mut store = SqliteStationDepartureStore::open(&db_path)?;
    let query = store.query(&args.station, &from, &to)?;

    if args.json {
        print_json(&StationQueryJson {
            station: args.station.trim().to_string(),
            from: from.clone(),
            to: to.clone(),
            dates: query.dates.clone(),
            count: query.rows.len(),
            departures: query.rows.iter().map(station_departure_json).collect(),
        })?;
        return Ok(ExitCode::SUCCESS);
    }

    println!("站名：{}", args.station.trim());
    if query.dates.is_empty() {
        println!("服务日：{from} → {to}（没有快照）");
    } else {
        println!("服务日：{from} → {to}（覆盖 {} 天）", query.dates.len());
    }
    println!("发车：{} 条", query.rows.len());
    for row in &query.rows {
        println!(
            "{}\t{}\t{}\t{}\t{}",
            row.service_date,
            format_hm_with_day(row.dep_min, 0),
            row.train_code,
            if row.station_code.is_empty() {
                "-"
            } else {
                row.station_code.as_str()
            },
            if row.cancelled { "停运" } else { "" }
        );
    }
    Ok(ExitCode::SUCCESS)
}

pub(super) fn run_snapshot_status(args: SnapshotStatusArgs) -> Result<ExitCode> {
    let data_dir = resolve_writable_data_dir(args.data_dir.as_deref())?;
    let db_path = resolve_snapshot_db(&data_dir, args.db.as_deref());
    let mut departures = SqliteStationDepartureStore::open(&db_path)?;
    let found = departures.query(&args.station, &args.date, &args.date)?;
    let mut codes = Vec::new();
    let mut seen = HashSet::new();
    for row in &found.rows {
        let code = base_code(&row.train_code);
        if !code.is_empty() && seen.insert(code.clone()) {
            codes.push(code);
        }
    }
    let departures = codes.len();
    let now_ms = jiff::Timestamp::now().as_millisecond();
    let identity = SqliteIdentityStore::open(&db_path)?;
    let origins = load_cached_origins(&data_dir).unwrap_or_else(|error| {
        eprintln!("读取在线入口失败，停运核验将跳过 12306：{error}");
        Default::default()
    });
    let mut verifier = NetworkStoppedVerifier::new(&origins, Some(Box::new(identity)), now_ms);
    let pending = verifier.pending_codes(&codes, &args.date, args.force);
    let selected: Vec<String> = pending.iter().take(args.budget).cloned().collect();
    let remaining = pending.len() - selected.len();
    let statuses = verifier.statuses_with(&selected, &args.date, args.force);
    let rows: Vec<(String, RunStatus)> = selected.into_iter().zip(statuses).collect();
    let running = rows
        .iter()
        .filter(|row| row.1 == RunStatus::Running)
        .count();
    let stopped = rows
        .iter()
        .filter(|row| row.1 == RunStatus::Stopped)
        .count();
    let unknown = rows.len() - running - stopped;

    if args.json {
        print_json(&SnapshotStatusJson {
            station: args.station.trim().to_string(),
            service_date: args.date.clone(),
            departures,
            budget: args.budget,
            checked: rows.len(),
            running,
            stopped,
            unknown,
            remaining,
            trains: rows
                .iter()
                .map(|(code, status)| SnapshotStatusTrainJson {
                    train_code: code.clone(),
                    status: status.as_i64(),
                })
                .collect(),
        })?;
        return Ok(ExitCode::SUCCESS);
    }

    println!("站名：{}", args.station.trim());
    println!("服务日：{}", args.date);
    println!(
        "发车车次：{departures}；本次核验：{}；运行 {running} / 停运 {stopped} / 未知 {unknown}；待核验：{remaining}",
        rows.len()
    );
    for (code, status) in rows {
        println!("{code}\t{}", status_text(status));
    }
    Ok(ExitCode::SUCCESS)
}

fn status_text(status: RunStatus) -> &'static str {
    match status {
        RunStatus::Running => "运行",
        RunStatus::Stopped => "停运",
        RunStatus::Unknown => "未知",
    }
}

pub(super) fn run_snapshot_discover(args: SnapshotDiscoverArgs) -> Result<ExitCode> {
    if !is_iso_date(&args.date) {
        bail!("--date 需要 YYYY-MM-DD，收到 {}", args.date);
    }
    let from = args.from.trim().to_string();
    let to = args.to.trim().to_string();
    if from.is_empty() || to.is_empty() {
        bail!("--from 与 --to 不能为空");
    }
    if from == to {
        bail!("--from 与 --to 不能相同");
    }
    let data_dir = resolve_writable_data_dir(args.data_dir.as_deref())?;
    let db_path = resolve_snapshot_db(&data_dir, args.db.as_deref());
    let cache_dir = resolve_snapshot_cache_dir(args.cache_dir.as_deref());
    let runtime_dir = cache_dir.join("runtime");
    let now_ms = jiff::Timestamp::now().as_millisecond();
    let origins = load_cached_origins(&data_dir).unwrap_or_else(|error| {
        eprintln!("读取在线入口失败，按查询补全将不访问 12306：{error}");
        Default::default()
    });
    let mut ledger = SqliteSnapshotLedger::open(&db_path)?;
    let mut stats = SqliteDiscoveryStatsStore::open_writable(&db_path)?;
    let mut cache = SqliteJsonCache::open(&db_path, now_ms)?;
    let log = |line: &str| eprintln!("[snapshots] {line}");
    let options = DiscoverWindowOptions {
        service_date: &args.date,
        from: &from,
        to: &to,
        budget: Some(args.budget),
        ttl_ms: None,
        now_ms,
        source: Some(DISCOVERY_AUDIT_SOURCE),
        source_priority: 100,
        log: Some(&log),
    };
    let mut discover = |service_date: &str, stations: &[String]| {
        let mut board_log = |line: &str| log(line);
        station_board::fetch_station_board(
            &origins,
            &runtime_dir,
            service_date,
            stations,
            &mut board_log,
        )
    };
    let mut fetch = |train_no: &str, service_date: &str| {
        train_stops::fetch_train_stops(&origins, train_no, service_date)
    };
    let result = discover_window_trains(
        &options,
        &mut ledger,
        Some(&mut cache),
        &mut discover,
        &mut fetch,
        Some(&mut stats),
    )
    .map_err(anyhow::Error::msg)?;

    if args.json {
        print_json(&DiscoverJson {
            data_dir: data_dir.display().to_string(),
            db: db_path.display().to_string(),
            cache_dir: cache_dir.display().to_string(),
            service_date: result.service_date.clone(),
            from: result.from.clone(),
            to: result.to.clone(),
            reason: result.reason.clone(),
            cached: result.cached,
            queried: result.queried,
            candidates: result.candidates,
            missing: result.missing,
            remaining: result.remaining,
            attempted: result.attempted,
            created: result.created,
            updated: result.updated,
            unchanged: result.unchanged,
            failed: result.failed,
            budget_skipped: result.budget_skipped,
            request_failed: result.request_failed,
            skipped: result
                .skipped
                .iter()
                .map(|skip| DiscoverySkipJson {
                    train_code: skip.train_code.clone(),
                    reason: skip.reason.clone(),
                })
                .collect(),
        })?;
    } else {
        let board = if result.cached {
            "缓存命中".to_string()
        } else {
            format!("查询 {} 站", result.queried)
        };
        println!("服务日：{}", result.service_date);
        println!("站对：{} → {}", result.from, result.to);
        println!(
            "车站大屏：{board}；候选：{}；缺口：{}",
            result.candidates, result.missing
        );
        println!(
            "尝试：{}；新增：{}；更新：{}；未变：{}；失败：{}；跳过：{}",
            result.attempted,
            result.created,
            result.updated,
            result.unchanged,
            result.failed,
            result.skipped.len()
        );
        println!(
            "剩余：{}；因预算延后：{}；大屏请求失败：{}",
            result.remaining,
            result.budget_skipped,
            if result.request_failed { "是" } else { "否" }
        );
        if !result.reason.is_empty() {
            println!("说明：{}", result.reason);
        }
        for skip in &result.skipped {
            println!("  跳过：{}\t{}", skip.train_code, skip.reason);
        }
    }

    if result.request_failed || result.failed > 0 {
        Ok(ExitCode::from(1))
    } else {
        Ok(ExitCode::SUCCESS)
    }
}

fn station_departure_json(row: &StationDepartureRow) -> StationDepartureJson {
    StationDepartureJson {
        service_date: row.service_date.clone(),
        station_name: row.station_name.clone(),
        station_code: row.station_code.clone(),
        train_code: row.train_code.clone(),
        train_no: row.train_no.clone(),
        dep_min: row.dep_min,
        stop_seq: row.stop_seq,
        cancelled: row.cancelled,
    }
}

fn audit_summary(rows: &[DiscoveryAuditRecord]) -> DiscoveryAuditSummaryJson {
    let mut summary = DiscoveryAuditSummaryJson::default();
    for row in rows {
        summary.runs += row.runs;
        summary.cached_runs += row.cached_runs;
        summary.queried += row.queried;
        summary.candidates += row.candidates;
        summary.missing += row.missing;
        summary.attempted += row.attempted;
        summary.created += row.created;
        summary.updated += row.updated;
        summary.unchanged += row.unchanged;
        summary.skipped += row.skipped;
        summary.skip_no_train_no += row.skip_no_train_no;
        summary.skip_not_in_sequence += row.skip_not_in_sequence;
        summary.skip_sparse_stops += row.skip_sparse_stops;
        summary.skip_other += row.skip_other;
        summary.failed += row.failed;
        summary.request_failures += row.request_failures;
        summary.budget_skipped += row.budget_skipped;
    }
    summary.write_rate = if summary.attempted > 0 {
        (summary.created + summary.updated) as f64 / summary.attempted as f64
    } else {
        0.0
    };
    summary.unattributed_skips = (summary.skipped
        - summary.skip_no_train_no
        - summary.skip_not_in_sequence
        - summary.skip_sparse_stops
        - summary.skip_other)
        .max(0);
    summary
}

fn skip_breakdown(
    skipped: i64,
    no_train_no: i64,
    not_in_sequence: i64,
    sparse_stops: i64,
    other: i64,
) -> String {
    let mut parts = Vec::new();
    if no_train_no > 0 {
        parts.push(format!("缺 train_no {no_train_no}"));
    }
    if not_in_sequence > 0 {
        parts.push(format!("不经区间 {not_in_sequence}"));
    }
    if sparse_stops > 0 {
        parts.push(format!("停站过少 {sparse_stops}"));
    }
    if other > 0 {
        parts.push(format!("其他 {other}"));
    }
    let attributed = no_train_no + not_in_sequence + sparse_stops + other;
    let unattributed = (skipped - attributed).max(0);
    if unattributed > 0 {
        parts.push(format!("旧记录未归因 {unattributed}"));
    }
    if parts.is_empty() {
        "—".to_string()
    } else {
        parts.join(" / ")
    }
}

pub(super) fn run_snapshot_discovery_stats(args: SnapshotDiscoveryStatsArgs) -> Result<ExitCode> {
    if args.from.as_deref().is_some_and(|from| !is_iso_date(from)) {
        bail!("--from 需要 YYYY-MM-DD");
    }
    if args.to.as_deref().is_some_and(|to| !is_iso_date(to)) {
        bail!("--to 需要 YYYY-MM-DD");
    }
    if matches!((&args.from, &args.to), (Some(from), Some(to)) if from > to) {
        bail!("--from 不能晚于 --to");
    }
    let data_dir = resolve_read_data_dir(args.data_dir.as_deref())?;
    let db_path = resolve_snapshot_db(&data_dir, args.db.as_deref());
    let store = SqliteDiscoveryStatsStore::open(&db_path)?;
    let filter = DiscoveryStatsFilter {
        from: args.from.clone(),
        to: args.to.clone(),
        station: args.station.clone(),
    };
    let rows = store.list(&filter)?;
    let plan_effects = store.list_plan_effects(&filter)?;
    let summary = audit_summary(&rows);
    let plan_summary = DiscoveryPlanEffectSummaryJson {
        runs: plan_effects.iter().map(|row| row.runs).sum(),
        plans_before: plan_effects.iter().map(|row| row.plans_before).sum(),
        plans_after: plan_effects.iter().map(|row| row.plans_after).sum(),
        plans_added: plan_effects.iter().map(|row| row.plans_added).sum(),
        improved_runs: plan_effects.iter().map(|row| row.improved_runs).sum(),
        unchanged_runs: plan_effects.iter().map(|row| row.unchanged_runs).sum(),
    };

    if args.json {
        print_json(&DiscoveryStatsJson {
            data_dir: data_dir.display().to_string(),
            db: db_path.display().to_string(),
            from: args.from.clone().unwrap_or_default(),
            to: args.to.clone().unwrap_or_default(),
            station: args.station.clone().unwrap_or_default(),
            count: rows.len(),
            summary,
            rows: rows.iter().map(discovery_audit_json).collect(),
            plan_effect: DiscoveryPlanEffectJson {
                count: plan_effects.len(),
                runs: plan_summary.runs,
                plans_before: plan_summary.plans_before,
                plans_after: plan_summary.plans_after,
                plans_added: plan_summary.plans_added,
                improved_runs: plan_summary.improved_runs,
                unchanged_runs: plan_summary.unchanged_runs,
                rows: plan_effects
                    .iter()
                    .map(discovery_plan_effect_row_json)
                    .collect(),
            },
        })?;
        return Ok(ExitCode::SUCCESS);
    }

    if rows.is_empty() && plan_effects.is_empty() {
        println!("还没有按查询补全的观测记录。");
        return Ok(ExitCode::SUCCESS);
    }

    println!("数据库：{}", db_path.display());
    println!(
        "发现观测：{} 组；运行 {} 次（未命中缓存 {} 次，缓存命中 {} 次）",
        rows.len(),
        summary.runs,
        summary.runs - summary.cached_runs,
        summary.cached_runs
    );
    println!(
        "候选 {}；缺口 {}；尝试 {}；写入 {}（新增 {} / 更新 {}）；未变 {}；跳过 {}；失败 {}；请求失败 {}；预算外 {}；写入率 {:.1}%",
        summary.candidates,
        summary.missing,
        summary.attempted,
        summary.created + summary.updated,
        summary.created,
        summary.updated,
        summary.unchanged,
        summary.skipped,
        summary.failed,
        summary.request_failures,
        summary.budget_skipped,
        summary.write_rate * 100.0
    );
    println!(
        "跳过归因：{}",
        skip_breakdown(
            summary.skipped,
            summary.skip_no_train_no,
            summary.skip_not_in_sequence,
            summary.skip_sparse_stops,
            summary.skip_other
        )
    );
    if !rows.is_empty() {
        println!();
        println!(
            "服务日\t站对\t来源\t运行\t尝试\t写入\t未变\t跳过\t跳因\t失败\t预算外\t剩余\t最近"
        );
        for row in &rows {
            println!(
                "{}\t{}→{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                row.service_date,
                row.from_station,
                row.to_station,
                row.source,
                row.runs,
                row.attempted,
                row.created + row.updated,
                row.unchanged,
                row.skipped,
                skip_breakdown(
                    row.skipped,
                    row.skip_no_train_no,
                    row.skip_not_in_sequence,
                    row.skip_sparse_stops,
                    row.skip_other
                ),
                row.failed + row.request_failures,
                row.budget_skipped,
                row.last_remaining,
                if row.last_at.is_empty() {
                    "—"
                } else {
                    row.last_at.as_str()
                }
            );
        }
    }
    if !plan_effects.is_empty() {
        println!();
        println!(
            "换乘段重查：{} 组；运行 {} 次；方案合计 {} → {}（增加 {}）；有增加 {} 次；未增加 {} 次",
            plan_effects.len(),
            plan_summary.runs,
            plan_summary.plans_before,
            plan_summary.plans_after,
            plan_summary.plans_added,
            plan_summary.improved_runs,
            plan_summary.unchanged_runs
        );
        println!("服务日\t查询站对\t运行\t方案前\t方案后\t增加\t最近");
        for row in &plan_effects {
            println!(
                "{}\t{}→{}\t{}\t{}\t{}\t{}\t{}",
                row.service_date,
                row.from_station,
                row.to_station,
                row.runs,
                row.plans_before,
                row.plans_after,
                row.plans_added,
                if row.last_at.is_empty() {
                    "—"
                } else {
                    row.last_at.as_str()
                }
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn discovery_audit_json(row: &DiscoveryAuditRecord) -> DiscoveryAuditJson {
    DiscoveryAuditJson {
        service_date: row.service_date.clone(),
        from_station: row.from_station.clone(),
        to_station: row.to_station.clone(),
        source: row.source.clone(),
        runs: row.runs,
        cached_runs: row.cached_runs,
        queried: row.queried,
        candidates: row.candidates,
        missing: row.missing,
        attempted: row.attempted,
        created: row.created,
        updated: row.updated,
        unchanged: row.unchanged,
        skipped: row.skipped,
        skip_no_train_no: row.skip_no_train_no,
        skip_not_in_sequence: row.skip_not_in_sequence,
        skip_sparse_stops: row.skip_sparse_stops,
        skip_other: row.skip_other,
        failed: row.failed,
        request_failures: row.request_failures,
        budget_skipped: row.budget_skipped,
        last_remaining: row.last_remaining,
        last_at: row.last_at.clone(),
    }
}

fn discovery_plan_effect_row_json(row: &DiscoveryPlanEffectRecord) -> DiscoveryPlanEffectRowJson {
    DiscoveryPlanEffectRowJson {
        service_date: row.service_date.clone(),
        from_station: row.from_station.clone(),
        to_station: row.to_station.clone(),
        runs: row.runs,
        plans_before: row.plans_before,
        plans_after: row.plans_after,
        plans_added: row.plans_added,
        improved_runs: row.improved_runs,
        unchanged_runs: row.unchanged_runs,
        last_at: row.last_at.clone(),
    }
}
