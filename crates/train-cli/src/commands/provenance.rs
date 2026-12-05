//! `provenance`：盘点派生数据来源、优先级与核验时间。

use anyhow::Result;
use serde::Serialize;
use train_host::data::{
    load_data_async, read_manual_stops_async, resolve_read_data_dir_with_source,
};
use train_host::manifest;
use train_host::provenance::{
    ProvenanceFilter, ProvenanceRecord, ProvenanceSummary, SqliteProvenanceStore, build,
};
use train_host::snapshots::{open_snapshots_db, resolve_snapshot_db};

use crate::args::ProvenanceArgs;
use crate::output::print_json;
use crate::runtime::block_on;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProvenanceJson {
    data_dir: String,
    db: String,
    total: usize,
    returned: usize,
    summary: Vec<ProvenanceSummary>,
    rows: Vec<ProvenanceRecord>,
}

pub(crate) fn run(args: ProvenanceArgs) -> Result<()> {
    let (dir, _) = resolve_read_data_dir_with_source(Some(&args.data_dir))?;
    let db_path = resolve_snapshot_db(&dir, args.db.as_deref());
    open_snapshots_db(&db_path)?;
    let loaded = block_on(load_data_async(&dir))?;
    let manual_stops = block_on(read_manual_stops_async(&dir));
    let data_manifest = block_on(manifest::read(&dir)).ok();
    let now = jiff::Timestamp::now().to_string();
    let built = build(
        &loaded.timetable,
        &manual_stops,
        data_manifest.as_ref(),
        &now,
    );

    let mut store = SqliteProvenanceStore::open(&db_path)?;
    store.record(&built, &now)?;
    let summary = store.summary()?;
    let filter = ProvenanceFilter {
        kind: args.kind,
        source: args.source,
        key: args.key,
    };
    let rows = store.list(&filter)?;
    let limit = if args.all { 0 } else { args.limit.min(10_000) };
    let returned = if limit == 0 {
        rows.as_slice()
    } else {
        &rows[..rows.len().min(limit)]
    };

    if args.json {
        print_json(&ProvenanceJson {
            data_dir: dir.display().to_string(),
            db: db_path.display().to_string(),
            total: rows.len(),
            returned: returned.len(),
            summary,
            rows: returned.to_vec(),
        })?;
        return Ok(());
    }

    println!("数据目录：{}", dir.display());
    println!("来源汇总：");
    for row in &summary {
        println!(
            "  {}\t{}\t优先级 {}\t{} 条\t{}",
            row.kind,
            row.source,
            row.source_priority,
            row.rows,
            if row.latest_checked_at.is_empty() {
                "—"
            } else {
                &row.latest_checked_at
            }
        );
    }
    println!(
        "明细：{} 条{}",
        rows.len(),
        if returned.len() < rows.len() {
            format!("（显示前 {} 条，--all 显示全部）", returned.len())
        } else {
            String::new()
        }
    );
    for row in returned {
        println!(
            "  {}\t{}\t{}\t{}\t{}",
            row.kind, row.key, row.source, row.checked_at, row.detail
        );
    }
    Ok(())
}
