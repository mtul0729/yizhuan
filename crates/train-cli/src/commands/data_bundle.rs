//! `data`：完整状态种子包的导出与导入。

use std::process::ExitCode;

use anyhow::{Result, bail};
use serde::Serialize;
use train_core::is_iso_date;
use train_host::snapshots::{
    BundleKind, ExportOptions, export_bundle, import_bundle, resolve_snapshot_db,
};

use crate::args::{DataArgs, DataCommand, DataExportArgs, DataImportArgs, DataProfile};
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

pub(crate) fn run_data(args: DataArgs) -> Result<ExitCode> {
    match args.command {
        DataCommand::Export(args) => run_export(args),
        DataCommand::Import(args) => run_import(args),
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
            out: args.out,
            force: args.force,
            base: args.base,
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
    let db = resolve_snapshot_db(&args.data_dir, args.db.as_deref());
    let summary = block_on(import_bundle(&args.source, &db))?;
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

fn profile_kind(profile: DataProfile) -> BundleKind {
    match profile {
        DataProfile::Seed => BundleKind::Seed,
        DataProfile::Candidate => BundleKind::Candidate,
    }
}
