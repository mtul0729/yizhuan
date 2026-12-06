//! `data source`：保存、查看与清除用户自己的 `source.json` 地址。

use std::process::ExitCode;

use anyhow::Result;
use serde::Serialize;
use train_host::data::absolute_path;
use train_host::data_source::{self, DataSourceCapabilities, DataSourceStatus};
use train_host::lulutong_update::AsyncNetworkBridge;
use train_host::source_check::{self, UrlProbe};

use crate::args::{
    DataSourceArgs, DataSourceCheckArgs, DataSourceClearArgs, DataSourceCommand, DataSourceSetArgs,
    DataSourceShowArgs,
};
use crate::output::print_json;
use crate::runtime::block_on;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SourceStatusJson {
    configured: bool,
    origin: String,
    url: Option<String>,
    capabilities: DataSourceCapabilities,
    summary: String,
    path: String,
}

#[derive(Serialize)]
struct ClearJson {
    cleared: bool,
    configured: bool,
    origin: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SourceCheckJson {
    ok: bool,
    source: String,
    probes: Vec<UrlProbe>,
}

pub(crate) fn run_data_source(args: DataSourceArgs) -> Result<ExitCode> {
    match args.command {
        DataSourceCommand::Set(args) => run_set(args),
        DataSourceCommand::Show(args) => run_show(args),
        DataSourceCommand::Check(args) => run_check(args),
        DataSourceCommand::Clear(args) => run_clear(args),
    }
}

fn run_set(args: DataSourceSetArgs) -> Result<ExitCode> {
    let data_dir = absolute_path(&args.data_dir);
    let path = data_source::path_for_data_dir(&data_dir);
    if let Some(file) = args.file {
        let source_path = absolute_path(&file);
        let config =
            block_on(data_source::load_document_async(&source_path)).map_err(anyhow::Error::msg)?;
        block_on(data_source::save_local_async(&path, &source_path, &config))
            .map_err(anyhow::Error::msg)?;
    } else {
        let url = args
            .url
            .ok_or_else(|| anyhow::Error::msg("缺少 source.json 地址或 --file"))?;
        let config = block_on(data_source::resolve_url_async(&AsyncNetworkBridge, &url))
            .map_err(anyhow::Error::msg)?;
        block_on(data_source::save_config_async(&path, &url, &config))
            .map_err(anyhow::Error::msg)?;
    }
    let status = block_on(data_source::status(&data_dir)).map_err(anyhow::Error::msg)?;
    print_status(&status, args.json)?;
    if !args.json {
        println!();
        println!("下一步：运行 `yizhuan update --dry-run` 检查更新。");
    }
    Ok(ExitCode::SUCCESS)
}

fn run_show(args: DataSourceShowArgs) -> Result<ExitCode> {
    let data_dir = absolute_path(&args.data_dir);
    let status = block_on(data_source::status(&data_dir)).map_err(anyhow::Error::msg)?;
    print_status(&status, args.json)?;
    Ok(ExitCode::SUCCESS)
}

fn run_check(args: DataSourceCheckArgs) -> Result<ExitCode> {
    let data_dir = absolute_path(&args.data_dir);
    let (config, source) = if let Some(file) = args.file {
        let source_path = absolute_path(&file);
        let config =
            block_on(data_source::load_document_async(&source_path)).map_err(anyhow::Error::msg)?;
        (config, source_path.display().to_string())
    } else {
        let loaded = block_on(data_source::resolve_async(&AsyncNetworkBridge, &data_dir))
            .map_err(anyhow::Error::msg)?;
        let source = data_source::path_for_data_dir(&data_dir)
            .display()
            .to_string();
        (loaded.config, source)
    };
    let probes = block_on(source_check::check_config(&config));
    let ok = !probes.is_empty() && probes.iter().all(UrlProbe::ok);
    if args.json {
        print_json(&SourceCheckJson { ok, source, probes })?;
    } else {
        println!("数据源检查：{source}");
        for probe in &probes {
            println!("{}", format_probe(probe));
        }
        let failed = probes.iter().filter(|probe| !probe.ok()).count();
        println!(
            "结果：{} 成功，{failed} 失败",
            probes.len().saturating_sub(failed)
        );
    }
    Ok(if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn format_probe(probe: &UrlProbe) -> String {
    let status = probe
        .status
        .map(|status| format!("HTTP {status}"))
        .unwrap_or_else(|| "无响应".to_string());
    let bytes = probe
        .bytes
        .map(format_bytes)
        .unwrap_or_else(|| "-".to_string());
    let error = probe
        .error
        .as_deref()
        .map(|error| format!("  错误：{error}"))
        .unwrap_or_default();
    format!(
        "{}. {:<7} {}  {status}  {} ms  {bytes}{error}",
        probe.order,
        probe.kind.as_str(),
        probe.url,
        probe.elapsed_ms
    )
}

fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KiB", "MiB", "GiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

fn run_clear(args: DataSourceClearArgs) -> Result<ExitCode> {
    let data_dir = absolute_path(&args.data_dir);
    let path = data_source::path_for_data_dir(&data_dir);
    block_on(data_source::clear_file(&path)).map_err(anyhow::Error::msg)?;
    let status = block_on(data_source::status(&data_dir)).map_err(anyhow::Error::msg)?;
    if args.json {
        print_json(&ClearJson {
            cleared: true,
            configured: status.configured,
            origin: status.origin,
        })?;
    } else if status.configured {
        println!("已清除本机数据源设置，但数据源仍由环境变量提供。");
    } else {
        println!("已清除数据源设置：{}", path.display());
    }
    Ok(ExitCode::SUCCESS)
}

fn print_status(status: &DataSourceStatus, json: bool) -> Result<()> {
    if json {
        return print_json(&SourceStatusJson {
            configured: status.configured,
            origin: status.origin.clone(),
            url: status.url.as_deref().map(data_source::redact_url),
            capabilities: status.capabilities.clone(),
            summary: status.summary.clone(),
            path: status.path.clone(),
        });
    }
    println!(
        "数据源：{}",
        if status.configured {
            "已配置"
        } else {
            "未配置"
        }
    );
    println!("能力：{}", capability_summary(&status.capabilities));
    if let Some(url) = status.url.as_deref() {
        println!("地址：{}", data_source::redact_url(url));
    }
    println!("说明：{}", status.summary);
    println!("设置文件：{}", status.path);
    if !status.configured {
        println!();
        println!("可以填写数据源地址，或直接运行 `yizhuan data import --from <数据包>`。");
    }
    Ok(())
}

fn capability_summary(capabilities: &DataSourceCapabilities) -> String {
    let mut parts = Vec::new();
    if capabilities.incremental_update {
        parts.push("增量更新".to_string());
    }
    if capabilities.package_import {
        parts.push("完整包导入".to_string());
    }
    if !capabilities.online_origins.is_empty() {
        parts.push(format!(
            "在线入口 {}",
            capabilities.online_origins.join("、")
        ));
    }
    if parts.is_empty() {
        "暂不可用（保存后更新时校验）".to_string()
    } else {
        parts.join("；")
    }
}
