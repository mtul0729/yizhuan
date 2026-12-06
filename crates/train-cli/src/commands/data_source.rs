//! `data source`：保存、查看与清除用户自己的 `source.json` 地址。

use std::process::ExitCode;

use anyhow::Result;
use serde::Serialize;
use train_host::data::absolute_path;
use train_host::data_source::{self, DataSourceStatus};
use train_host::lulutong_update::AsyncNetworkBridge;

use crate::args::{
    DataSourceArgs, DataSourceClearArgs, DataSourceCommand, DataSourceSetArgs, DataSourceShowArgs,
};
use crate::output::print_json;
use crate::runtime::block_on;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SourceStatusJson {
    configured: bool,
    origin: String,
    url: Option<String>,
    kind: Option<String>,
    summary: String,
    path: String,
}

#[derive(Serialize)]
struct ClearJson {
    cleared: bool,
    configured: bool,
    origin: String,
}

pub(crate) fn run_data_source(args: DataSourceArgs) -> Result<ExitCode> {
    match args.command {
        DataSourceCommand::Set(args) => run_set(args),
        DataSourceCommand::Show(args) => run_show(args),
        DataSourceCommand::Clear(args) => run_clear(args),
    }
}

fn run_set(args: DataSourceSetArgs) -> Result<ExitCode> {
    let data_dir = absolute_path(&args.data_dir);
    let config = block_on(data_source::resolve_url_async(
        &AsyncNetworkBridge,
        &args.url,
    ))
    .map_err(anyhow::Error::msg)?;
    let path = data_source::path_for_data_dir(&data_dir);
    block_on(data_source::save_url_async(&path, &args.url, config.kind()))
        .map_err(anyhow::Error::msg)?;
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
            kind: status.kind.map(|kind| kind.as_str().to_string()),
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
    if let Some(kind) = status.kind {
        println!("类型：{}", kind.summary());
    }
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
