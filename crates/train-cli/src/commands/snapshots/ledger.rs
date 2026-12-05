use std::collections::HashMap;
use std::path::Path;

use anyhow::{Result, bail};
use train_core::{
    RetentionOptions, SnapshotPlanEntry, SnapshotPlanState, SnapshotSynchronizer, SnapshotWindow,
    UpdateOutcome, is_iso_date, plan_retention,
};
use train_host::snapshots::{PruneCounts, SqliteSnapshotLedger, resolve_snapshot_db};

use super::shared::format_timestamp_ms;
use crate::args::{SnapshotEnqueueArgs, SnapshotListArgs, SnapshotPruneArgs};
use crate::output::{
    SnapshotDayJson, SnapshotJobJson, SnapshotListJson, SnapshotPlanEntryJson, SnapshotPlanJson,
    SnapshotPruneJson, SnapshotSummaryJson, SnapshotWindowJson, print_json,
};

pub(super) fn run_snapshot_enqueue(args: SnapshotEnqueueArgs) -> Result<()> {
    if !is_iso_date(&args.date) {
        bail!("--date 需要 YYYY-MM-DD，收到 {}", args.date);
    }
    if !(0..=5).contains(&args.days) {
        bail!("--days 需要在 0–5 之间");
    }
    let db_path = resolve_snapshot_db(&args.data_dir, args.db.as_deref());
    let mut ledger = SqliteSnapshotLedger::open(&db_path)?;
    let mut sync = SnapshotSynchronizer::new(&mut ledger, |_service_date: &str| {
        std::result::Result::<UpdateOutcome, String>::Err("盘点入队不执行物化".to_string())
    });
    let now_ms = jiff::Timestamp::now().as_millisecond();
    let planned = sync
        .enqueue(&args.date, args.days, now_ms)
        .map_err(anyhow::Error::msg)?;
    print_snapshot_plan(&db_path, &planned.window, &planned.entries, args.json)
}

pub(super) fn print_snapshot_plan(
    db_path: &Path,
    window: &SnapshotWindow,
    entries: &[SnapshotPlanEntry],
    json: bool,
) -> Result<()> {
    if json {
        print_json(&SnapshotPlanJson {
            db: db_path.display().to_string(),
            window: SnapshotWindowJson {
                travel_date: window.travel_date.clone(),
                start: window.start.clone(),
                end: window.end.clone(),
                days: window.days,
                dates: window.dates.clone(),
            },
            entries: entries.iter().map(snapshot_plan_entry_json).collect(),
        })?;
        return Ok(());
    }
    let remaining = entries
        .iter()
        .filter(|entry| entry.state != SnapshotPlanState::Fresh)
        .count();
    println!(
        "乘车日：{}；窗口 {} → {}（{} 个服务日）；仍需刷新：{}",
        window.travel_date,
        window.start,
        window.end,
        window.dates.len(),
        remaining
    );
    println!("数据库：{}", db_path.display());
    println!("日期\t状态\t车次\t尝试\t下次可试\t错误");
    for entry in entries {
        let not_before = if entry.not_before > 0 {
            format_timestamp_ms(entry.not_before)
        } else {
            "—".to_string()
        };
        let error = if entry.error.is_empty() {
            "—"
        } else {
            entry.error.as_str()
        };
        println!(
            "{}\t{}\t{}\t{}\t{}\t{}",
            entry.service_date,
            entry.state.as_str(),
            entry.train_count,
            entry.attempts,
            not_before,
            error
        );
    }
    Ok(())
}

pub(super) fn run_snapshot_list(args: SnapshotListArgs) -> Result<()> {
    let db_path = resolve_snapshot_db(&args.data_dir, args.db.as_deref());
    let ledger = SqliteSnapshotLedger::open(&db_path)?;
    let summaries = ledger.list_snapshot_summaries()?;
    let days = ledger.list_days()?;
    let jobs = ledger.list_jobs()?;

    let mut dates: Vec<String> = summaries
        .iter()
        .map(|summary| summary.service_date.clone())
        .chain(days.iter().map(|day| day.service_date.clone()))
        .collect();
    dates.sort();
    dates.dedup();
    let summary_by_date: HashMap<&str, _> = summaries
        .iter()
        .map(|summary| (summary.service_date.as_str(), summary))
        .collect();
    let day_by_date: HashMap<&str, _> = days
        .iter()
        .map(|day| (day.service_date.as_str(), day))
        .collect();
    let snapshots: Vec<SnapshotSummaryJson> = dates
        .iter()
        .map(|service_date| {
            let summary = summary_by_date.get(service_date.as_str());
            let day = day_by_date.get(service_date.as_str());
            SnapshotSummaryJson {
                service_date: service_date.clone(),
                train_count: summary.map_or(0, |summary| summary.train_count),
                revision: summary.map_or(0, |summary| summary.revision),
                status: day
                    .map_or("snapshot-only", |day| day.status.as_str())
                    .to_string(),
                fetched_at: day.map_or("", |day| day.fetched_at.as_str()).to_string(),
                error: day.map_or("", |day| day.error.as_str()).to_string(),
            }
        })
        .collect();

    if args.json {
        print_json(&SnapshotListJson {
            db: db_path.display().to_string(),
            count: snapshots.len(),
            snapshots,
            days: days
                .iter()
                .map(|day| SnapshotDayJson {
                    service_date: day.service_date.clone(),
                    status: day.status.as_str().to_string(),
                    source: day.source.clone(),
                    data_version: day.data_version.clone(),
                    train_count: day.train_count,
                    fetched_at: day.fetched_at.clone(),
                    error: day.error.clone(),
                })
                .collect(),
            jobs: jobs
                .iter()
                .map(|job| SnapshotJobJson {
                    service_date: job.service_date.clone(),
                    state: job.state.as_str().to_string(),
                    priority: job.priority,
                    attempts: job.attempts,
                    last_error: job.last_error.clone(),
                    not_before: job.not_before,
                    created_at: job.created_at.clone(),
                    started_at: job.started_at.clone(),
                    finished_at: job.finished_at.clone(),
                })
                .collect(),
        })?;
        return Ok(());
    }

    println!("数据库：{}", db_path.display());
    if snapshots.is_empty() && days.is_empty() && jobs.is_empty() {
        println!("还没有日期快照或账本记录。");
        return Ok(());
    }
    if !snapshots.is_empty() {
        println!("日期\t车次\trev\t状态\t取数时间\t错误");
        for row in &snapshots {
            let fetched_at = if row.fetched_at.is_empty() {
                "—"
            } else {
                row.fetched_at.as_str()
            };
            let error = if row.error.is_empty() {
                "—"
            } else {
                row.error.as_str()
            };
            println!(
                "{}\t{}\t{}\t{}\t{}\t{}",
                row.service_date, row.train_count, row.revision, row.status, fetched_at, error
            );
        }
    }
    if !jobs.is_empty() {
        println!("刷新任务：");
        println!("日期\t状态\t优先级\t尝试\t下次可试\t最近错误");
        for job in &jobs {
            let not_before = if job.not_before > 0 {
                format_timestamp_ms(job.not_before)
            } else {
                "—".to_string()
            };
            let error = if job.last_error.is_empty() {
                "—"
            } else {
                job.last_error.as_str()
            };
            println!(
                "{}\t{}\t{}\t{}\t{}\t{}",
                job.service_date,
                job.state.as_str(),
                job.priority,
                job.attempts,
                not_before,
                error
            );
        }
    }
    Ok(())
}

pub(super) fn snapshot_plan_entry_json(entry: &SnapshotPlanEntry) -> SnapshotPlanEntryJson {
    SnapshotPlanEntryJson {
        service_date: entry.service_date.clone(),
        state: entry.state.as_str().to_string(),
        train_count: entry.train_count,
        fetched_at: entry.fetched_at.clone(),
        attempts: entry.attempts,
        not_before: entry.not_before,
        error: entry.error.clone(),
    }
}

pub(super) fn run_snapshot_prune(args: SnapshotPruneArgs) -> Result<()> {
    if let Some(date) = args.date.as_deref()
        && !is_iso_date(date)
    {
        bail!("--date 需要 YYYY-MM-DD，收到 {date}");
    }
    if !(0..=365).contains(&args.keep_past) {
        bail!("--keep-past 需要在 0–365 之间");
    }
    if let Some(days) = args.keep_future
        && !(0..=365).contains(&days)
    {
        bail!("--keep-future 需要在 0–365 之间");
    }
    if !(1..=1000).contains(&args.keep_min) {
        bail!("--keep-min 需要在 1–1000 之间");
    }

    let today = match args.date {
        Some(date) => date,
        None => jiff::ZonedDateTime::now().date().to_string(),
    };
    let options = RetentionOptions {
        today,
        keep_past_days: args.keep_past,
        keep_future_days: args.keep_future,
        keep_min_snapshots: args.keep_min,
    };
    let db_path = resolve_snapshot_db(&args.data_dir, args.db.as_deref());
    let mut ledger = SqliteSnapshotLedger::open(&db_path)?;
    let dates = ledger.list_snapshot_dates()?;
    let plan = plan_retention(&dates, &options).map_err(anyhow::Error::msg)?;
    let now_ms = jiff::Timestamp::now().as_millisecond();
    let counts = ledger.prune(&plan, now_ms)?;
    print_snapshot_prune(&plan, &counts, args.json)
}

fn print_snapshot_prune(
    plan: &train_core::RetentionPlan,
    counts: &PruneCounts,
    json: bool,
) -> Result<()> {
    if json {
        print_json(&SnapshotPruneJson {
            today: plan.today.clone(),
            keep_from: plan.keep_from.clone(),
            keep_to: plan.keep_to.clone(),
            removed: plan.removed.clone(),
            ledger_rows: counts.ledger_rows,
            service_status_rows: counts.service_status_rows,
            identity_rows: counts.identity_rows,
        })?;
        return Ok(());
    }
    let keep_to = if plan.keeps_future() {
        "未来全保留".to_string()
    } else {
        plan.keep_to.clone()
    };
    println!(
        "保留窗口：{} → {}（今天 {}）",
        plan.keep_from, keep_to, plan.today
    );
    let removed_detail = if plan.removed.is_empty() {
        String::new()
    } else {
        format!("（{}）", plan.removed.join("、"))
    };
    println!("已删除快照：{}{}", plan.removed.len(), removed_detail);
    println!("已清理账本行：{}", counts.ledger_rows);
    println!("已清理逐车开行状态：{}", counts.service_status_rows);
    println!("已清理车次身份：{}", counts.identity_rows);
    Ok(())
}
