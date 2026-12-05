use std::fs;

use anyhow::{Context, Result, bail};
use train_core::lulutong::{
    build_timetable_text, mark_cancelled, parse_all_buckets, read_cancellations, read_index_file,
    read_rule_file,
};
use train_host::data::{read_runtime_bytes, read_runtime_text};

use crate::args::SnapshotRenderArgs;

pub(super) fn run_snapshot_render(args: SnapshotRenderArgs) -> Result<()> {
    if !train_core::is_iso_date(&args.date) {
        bail!("--date 需要 YYYY-MM-DD，收到 {}", args.date);
    }
    let date: jiff::civil::Date = args
        .date
        .parse()
        .map_err(|error| anyhow::anyhow!("解析乘车日期失败：{error}"))?;
    let train_index = read_runtime_bytes(&args.runtime, &["t_i", "t.i"])?;
    let station_index = read_runtime_bytes(&args.runtime, &["s_i", "s.i"])?;
    let rule_text = read_runtime_text(&args.runtime, &["t_rule", "t.rule"]).unwrap_or_default();
    let train_names = read_index_file(&train_index);
    let station_names = read_index_file(&station_index);
    let rules = read_rule_file(&rule_text);
    if train_names.is_empty() || station_names.is_empty() {
        bail!("离线数据文件不完整（缺少 t_i 或 s_i）");
    }

    let mut buckets = std::collections::BTreeMap::new();
    for entry in fs::read_dir(&args.runtime)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(bucket) = bucket_number(&name.to_string_lossy()) else {
            continue;
        };
        buckets.insert(bucket, fs::read(entry.path())?);
    }
    if buckets.is_empty() {
        bail!("离线数据目录没有 t*.dat：{}", args.runtime.display());
    }

    let mut records = parse_all_buckets(&buckets, date, &train_names, &station_names, &rules);
    let mut cancelled_codes = 0;
    if let Ok(bytes) = fs::read(args.runtime.join("sch.dat")) {
        cancelled_codes = mark_cancelled(&mut records, date, &read_cancellations(&bytes)).len();
    }
    let version = match args.version {
        Some(version) => version,
        None => read_runtime_text(&args.runtime, &["ver.txt"])
            .unwrap_or_default()
            .trim()
            .to_string(),
    };
    let text = build_timetable_text(date, &version, &mut records);
    match args.out {
        Some(path) => {
            fs::write(&path, text).with_context(|| format!("写入时刻表失败：{}", path.display()))?
        }
        None => print!("{text}"),
    }
    eprintln!(
        "已解析 {} 趟（停运 {} 趟），离线版本 {}",
        records.len(),
        cancelled_codes,
        version
    );
    Ok(())
}

/// 从 `t12.dat` 这类文件名提取分桶序号；不匹配时返回 `None`。
fn bucket_number(name: &str) -> Option<u32> {
    let lower = name.to_ascii_lowercase();
    let digits = lower.strip_prefix('t')?.strip_suffix(".dat")?;
    if digits.is_empty() || !digits.chars().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}
