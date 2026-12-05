//! `data-check`：生成或校验数据清单，并报告数据规模。

use std::process::ExitCode;

use anyhow::Result;
use serde::Serialize;
use train_host::data::{load_data_async, resolve_read_data_dir_with_source};
use train_host::manifest;

use crate::args::DataCheckArgs;
use crate::output::print_json;
use crate::runtime::block_on;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DataCheckJson {
    ok: bool,
    data_dir: String,
    source: &'static str,
    data_version: String,
    service_date: String,
    station_count: usize,
    train_count: usize,
    manifest: &'static str,
    problems: Vec<String>,
    warnings: Vec<String>,
}

pub(crate) fn run(args: DataCheckArgs) -> Result<ExitCode> {
    let (dir, source) = resolve_read_data_dir_with_source(Some(&args.data_dir))?;
    let loaded = block_on(load_data_async(&dir))?;
    let data = &loaded.timetable;

    let mut problems = Vec::new();
    let mut warnings: Vec<String> = data
        .warnings
        .iter()
        .filter(|line| !line.contains(manifest::DATA_MANIFEST_FILE))
        .cloned()
        .collect();
    let (mut state, found) = match block_on(inspect_manifest(&dir, args.write_manifest)) {
        Ok(value) => value,
        Err(error) => {
            problems.push(error.to_string());
            ("invalid", Vec::new())
        }
    };
    problems.extend(found);
    if state == "missing" {
        warnings.push(format!(
            "未找到 {}；运行 data-check --write-manifest 生成，或执行 update --apply。",
            manifest::DATA_MANIFEST_FILE
        ));
    }
    if !problems.is_empty() {
        state = "invalid";
    }

    let failed = !problems.is_empty() || (args.strict && !warnings.is_empty());
    let label = match state {
        "ok" => "正常",
        "invalid" => "校验失败",
        _ => "缺失",
    };

    if args.json {
        print_json(&DataCheckJson {
            ok: !failed,
            data_dir: dir.display().to_string(),
            source,
            data_version: data.data_version.clone(),
            service_date: data.service_date.clone(),
            station_count: data.stations.len(),
            train_count: data.trains.len(),
            manifest: state,
            problems,
            warnings,
        })?;
    } else {
        println!("数据目录：{}", dir.display());
        println!("数据来源：{source}");
        println!(
            "数据版本：{}",
            if data.data_version.is_empty() {
                "—"
            } else {
                &data.data_version
            }
        );
        println!(
            "开行日期：{}",
            if data.service_date.is_empty() {
                "—"
            } else {
                &data.service_date
            }
        );
        println!("车站：{} 个", data.stations.len());
        println!("车次：{} 趟", data.trains.len());
        println!("数据清单：{label}");
        for warning in &warnings {
            eprintln!("警告：{warning}");
        }
        for problem in &problems {
            eprintln!("错误：{problem}");
        }
        if !failed {
            println!("校验通过。");
        }
    }

    Ok(if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

async fn inspect_manifest(
    dir: &std::path::Path,
    write: bool,
) -> Result<(&'static str, Vec<String>)> {
    let path = dir.join(manifest::DATA_MANIFEST_FILE);
    if tokio::fs::metadata(&path).await.is_err() {
        if !write {
            return Ok(("missing", Vec::new()));
        }
        manifest::write(dir).await?;
    }
    let expected = manifest::read(dir).await?;
    let problems = manifest::verify_against(dir, &expected).await?;
    Ok((if problems.is_empty() { "ok" } else { "invalid" }, problems))
}
