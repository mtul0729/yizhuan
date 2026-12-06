//! `data`：完整状态种子包的导出与导入。

use std::process::ExitCode;

use anyhow::{Result, bail};
use serde::Serialize;
use train_core::is_iso_date;
use train_host::snapshots::{
    BundleKind, DiffSummary, ExportOptions, ImportOptions, MergeOptions, MergeSummary, diff_bundle,
    export_bundle, import_bundle, import_package, merge_bundle, resolve_snapshot_db,
    state_data_dir,
};

use crate::args::{
    DataArgs, DataCommand, DataDiffArgs, DataExportArgs, DataImportArgs, DataMergeArgs, DataProfile,
};
use crate::commands::run_data_source;
use crate::output::print_json;
use crate::runtime::block_on;

#[derive(Serialize)]
struct TableJson {
    name: String,
    rows: u64,
    size: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportJson {
    out: String,
    kind: String,
    bundle_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    base_bundle_id: Option<String>,
    service_date: String,
    data_version: String,
    tables: Vec<TableJson>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ImportJson {
    db: String,
    bundle_id: String,
    service_date: String,
    data_version: String,
    station_departure_rows: usize,
    text_bytes: usize,
    tables: Vec<TableJson>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MergeJson {
    out: String,
    bundle_id: String,
    service_date: String,
    data_version: String,
    accepted_conflicts: usize,
    changed: bool,
    tables: Vec<TableJson>,
}

pub(crate) fn run_data(args: DataArgs) -> Result<ExitCode> {
    match args.command {
        DataCommand::Export(args) => run_export(args),
        DataCommand::Import(args) => run_import(args),
        DataCommand::Diff(args) => run_diff(args),
        DataCommand::Merge(args) => run_merge(args),
        DataCommand::Source(args) => run_data_source(args),
    }
}

fn run_export(args: DataExportArgs) -> Result<ExitCode> {
    if !is_iso_date(&args.date) {
        bail!("--date 需要 YYYY-MM-DD，收到 {}", args.date);
    }
    let db = resolve_snapshot_db(&args.data_dir, args.db.as_deref());
    let summary = block_on(export_bundle(
        &db,
        ExportOptions {
            profile: profile_kind(args.profile),
            service_date: args.date,
            data_dir: args.data_dir,
            out: args.out,
            force: args.force,
            base: args.base,
            with_base: args.with_base,
        },
    ))?;
    let manifest = &summary.manifest;
    if args.json {
        print_json(&ExportJson {
            out: summary.out.display().to_string(),
            kind: manifest.kind.as_str().to_string(),
            bundle_id: manifest.bundle_id.clone(),
            base_bundle_id: manifest.base_bundle_id.clone(),
            service_date: manifest.service_date.clone(),
            data_version: manifest.data_version.clone(),
            tables: manifest
                .tables
                .iter()
                .map(|table| TableJson {
                    name: table.name.clone(),
                    rows: table.rows,
                    size: table.size,
                })
                .collect(),
        })?;
    } else {
        println!(
            "已导出{}：{}",
            match manifest.kind {
                BundleKind::Seed => "种子包",
                BundleKind::Candidate => "候选批次",
            },
            summary.out.display()
        );
        println!("服务日：{}", manifest.service_date);
        println!("数据版本：{}", manifest.data_version);
        println!("bundleId：{}", manifest.bundle_id);
        if let Some(base) = &manifest.base_bundle_id {
            println!("baseBundleId：{base}");
        }
        for table in &manifest.tables {
            println!("{}：{} 行 · {} 字节", table.name, table.rows, table.size);
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn run_import(args: DataImportArgs) -> Result<ExitCode> {
    let data_dir = args
        .data_dir
        .map(|path| train_host::data::absolute_path(&path))
        .unwrap_or_else(state_data_dir);
    let (summary, base_files) = match args.db {
        Some(db) => {
            let summary = block_on(import_bundle(&args.source, &db))?;
            (summary, 0)
        }
        None => {
            let summary = block_on(import_package(
                &args.source,
                &data_dir,
                ImportOptions { force: args.force },
            ))?;
            let base_files = summary.base_files;
            (summary.into(), base_files)
        }
    };
    let manifest = &summary.manifest;
    if args.json {
        print_json(&ImportJson {
            db: summary.db.display().to_string(),
            bundle_id: manifest.bundle_id.clone(),
            service_date: manifest.service_date.clone(),
            data_version: manifest.data_version.clone(),
            station_departure_rows: summary.station_departure_rows,
            text_bytes: summary.text_bytes,
            tables: summary
                .table_rows
                .iter()
                .map(|(name, rows)| TableJson {
                    name: name.clone(),
                    rows: *rows,
                    size: manifest
                        .tables
                        .iter()
                        .find(|table| table.name == *name)
                        .map_or(0, |table| table.size),
                })
                .collect(),
        })?;
    } else {
        println!("已导入种子包到：{}", summary.db.display());
        if base_files > 0 {
            println!("静态数据：{base_files} 个文件已写入 {}", data_dir.display());
        }
        println!("服务日：{}", manifest.service_date);
        println!("数据版本：{}", manifest.data_version);
        println!("bundleId：{}", manifest.bundle_id);
        for (name, rows) in &summary.table_rows {
            println!("{name}：{rows} 行");
        }
        println!("station_departure：{} 行", summary.station_departure_rows);
    }
    Ok(ExitCode::SUCCESS)
}

fn run_diff(args: DataDiffArgs) -> Result<ExitCode> {
    let summary = block_on(diff_bundle(&args.seed, &args.candidate))?;
    if args.json {
        print_json(&summary)?;
        return Ok(ExitCode::SUCCESS);
    }
    print_diff(&summary, args.limit);
    Ok(ExitCode::SUCCESS)
}

fn run_merge(args: DataMergeArgs) -> Result<ExitCode> {
    let summary = block_on(merge_bundle(
        &args.seed,
        &args.candidate,
        MergeOptions {
            out: args.out,
            force: args.force,
            accept_conflicts: args.accept_conflict,
        },
    ))?;
    if args.json {
        print_json(&MergeJson {
            out: summary.out.display().to_string(),
            bundle_id: summary.manifest.bundle_id.clone(),
            service_date: summary.manifest.service_date.clone(),
            data_version: summary.manifest.data_version.clone(),
            accepted_conflicts: summary.accepted_conflicts,
            changed: summary.changed,
            tables: table_json(&summary),
        })?;
    } else {
        println!("已生成新种子：{}", summary.out.display());
        println!("服务日：{}", summary.manifest.service_date);
        println!("数据版本：{}", summary.manifest.data_version);
        println!("bundleId：{}", summary.manifest.bundle_id);
        println!("是否变更：{}", if summary.changed { "是" } else { "否" });
        if summary.accepted_conflicts > 0 {
            println!("已确认冲突：{}", summary.accepted_conflicts);
        }
        for table in &summary.manifest.tables {
            println!("{}：{} 行 · {} 字节", table.name, table.rows, table.size);
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn print_diff(summary: &DiffSummary, limit: usize) {
    println!("种子 bundleId：{}", summary.seed_bundle_id);
    println!("候选 bundleId：{}", summary.candidate_bundle_id);
    if !summary.base_matches {
        println!("基线：不匹配（候选已过期，不能直接合并）");
    }
    let counts = summary.counts;
    println!(
        "add {} · update {} · same {} · conflict {} · stale {} · invalid {} · ignored {}",
        counts.add,
        counts.update,
        counts.same,
        counts.conflict,
        counts.stale,
        counts.invalid,
        counts.ignored
    );
    for entry in summary.entries.iter().take(limit) {
        println!(
            "{:<9} {}:{} — {}",
            entry.status.as_str(),
            entry.table.as_str(),
            entry.key,
            entry.reason
        );
    }
    if summary.entries.len() > limit {
        println!(
            "… 还有 {} 条，用 --json 查看全部",
            summary.entries.len() - limit
        );
    }
}

fn table_json(summary: &MergeSummary) -> Vec<TableJson> {
    summary
        .manifest
        .tables
        .iter()
        .map(|table| TableJson {
            name: table.name.clone(),
            rows: table.rows,
            size: table.size,
        })
        .collect()
}

fn profile_kind(profile: DataProfile) -> BundleKind {
    match profile {
        DataProfile::Seed => BundleKind::Seed,
        DataProfile::Candidate => BundleKind::Candidate,
    }
}
