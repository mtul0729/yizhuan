use std::process::ExitCode;

use anyhow::{Result, bail};
use train_core::{DEFAULT_SNAPSHOT_MAX_ATTEMPTS, SnapshotSynchronizer, is_iso_date};
use train_host::data::{resolve_snapshot_cache_dir, resolve_writable_data_dir};
use train_host::data_source::load_cached_origins;
use train_host::lulutong_update::{AsyncNetworkBridge, LuLuTongMaterializer, prepare_update_async};
use train_host::snapshots::{
    DEFAULT_IDENTITY_BUDGET, IdentityFiller, SqliteSnapshotLedger, resolve_snapshot_db,
};

use super::ledger::snapshot_plan_entry_json;
use crate::args::SnapshotSyncArgs;
use crate::output::{
    SnapshotSyncFailureJson, SnapshotSyncJson, SnapshotSyncWindowJson, print_json,
};
use crate::runtime::block_on;

pub(super) fn run_snapshot_sync(args: SnapshotSyncArgs) -> Result<ExitCode> {
    if !is_iso_date(&args.date) {
        bail!("--date 需要 YYYY-MM-DD，收到 {}", args.date);
    }
    if !(0..=5).contains(&args.days) {
        bail!("--days 需要在 0–5 之间");
    }
    if !(1..=1440).contains(&args.ttl) {
        bail!("--ttl 需要在 1–1440 之间");
    }
    let data_dir = resolve_writable_data_dir(args.data_dir.as_deref())?;
    let db_path = resolve_snapshot_db(&data_dir, args.db.as_deref());
    let cache_dir = resolve_snapshot_cache_dir(args.cache_dir.as_deref());
    let now_ms = jiff::Timestamp::now().as_millisecond();
    let mut ledger = SqliteSnapshotLedger::open(&db_path)?;
    let json = args.json;
    let origins = load_cached_origins(&data_dir).unwrap_or_else(|error| {
        eprintln!("读取在线入口失败，车次身份补全将跳过 12306 搜索：{error}");
        Default::default()
    });
    let identity = IdentityFiller::new(
        db_path.clone(),
        cache_dir.clone(),
        DEFAULT_IDENTITY_BUDGET,
        origins.clone(),
        move |line| {
            if json {
                eprintln!("[snapshots] {line}");
            }
        },
    );
    let prepared = if args.budget > 0 {
        let log = |line: &str| {
            if json {
                eprintln!("[snapshots] {line}");
            }
        };
        Some(
            block_on(prepare_update_async(
                &AsyncNetworkBridge,
                &cache_dir,
                &data_dir,
                &log,
            ))
            .map_err(anyhow::Error::msg)?,
        )
    } else {
        None
    };
    let mut materializer = LuLuTongMaterializer::new(
        cache_dir,
        data_dir.clone(),
        now_ms,
        args.with_temp,
        move |line| {
            if json {
                eprintln!("[snapshots] {line}");
            }
        },
    );
    if let Some(prepared) = prepared {
        materializer = materializer.with_prepared(prepared);
        if let Err(error) = materializer.install_prepared_archive() {
            eprintln!("[snapshots] 解包离线数据失败：{error}");
        }
    }
    let mut sync = SnapshotSynchronizer::new(&mut ledger, materializer)
        .with_limits(args.ttl * 60_000, DEFAULT_SNAPSHOT_MAX_ATTEMPTS)
        .with_force(args.force)
        .with_identity_filler(identity);
    let report = sync
        .sync_window(&args.date, args.days, args.budget, now_ms)
        .map_err(anyhow::Error::msg)?;

    if args.json {
        print_json(&SnapshotSyncJson {
            travel_date: report.travel_date.clone(),
            window: SnapshotSyncWindowJson {
                start: report.window.window.start.clone(),
                end: report.window.window.end.clone(),
                dates: report.window.window.dates.clone(),
            },
            budget: report.budget,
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
            identities: report.identities,
            entries: report
                .entries
                .iter()
                .map(snapshot_plan_entry_json)
                .collect(),
        })?;
    } else {
        print_snapshot_sync(&report);
    }
    if report.failed.is_empty() {
        Ok(ExitCode::SUCCESS)
    } else {
        Ok(ExitCode::from(1))
    }
}

fn print_snapshot_sync(report: &train_core::SnapshotSyncReport) {
    println!("乘车日：{}", report.travel_date);
    println!(
        "同步窗口：{} → {}（{} 个服务日）",
        report.window.window.start,
        report.window.window.end,
        report.window.window.dates.len()
    );
    println!(
        "本次预算：{}；已刷新：{}；失败：{}；仍需刷新：{}；补车次身份：{}",
        report.budget,
        report.refreshed.len(),
        report.failed.len(),
        report.remaining,
        report.identities
    );
    for entry in &report.entries {
        print!(
            "  {}\t{:<8}\t车次 {}",
            entry.service_date,
            entry.state.as_str(),
            entry.train_count
        );
        if !entry.error.is_empty() {
            print!("\t{}", entry.error);
        }
        println!();
    }
}
