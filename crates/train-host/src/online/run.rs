use anyhow::{Result, anyhow};
use train_core::{format_online_result, format_seat_change_result, parse_online_query};

use crate::data_source::UpstreamOrigins;

use super::{ClientOptions, HttpTransport, OnlineCache, OnlineClient, SeatStops};

pub struct OnlineRunOptions<'a> {
    pub train: &'a str,
    pub date: &'a str,
    pub from: &'a str,
    pub to: &'a str,
    pub seat_change: bool,
    pub stops: Option<SeatStops>,
    pub aliases: Vec<String>,
    pub cache: Option<Box<dyn OnlineCache>>,
    pub origins: UpstreamOrigins,
    pub json: bool,
}

/// 构建查询并执行一次在线增强；打印格式与 TypeScript CLI 对齐。
pub async fn run(options: OnlineRunOptions<'_>) -> Result<()> {
    let query = parse_online_query(options.train, options.date, options.from, options.to)
        .map_err(|error| anyhow!(error))?;
    let mut client = OnlineClient::new(
        HttpTransport,
        ClientOptions {
            origins: options.origins,
            ..ClientOptions::default()
        },
    );
    if let Some(cache) = options.cache {
        client = client.with_cache(cache);
    }
    if options.seat_change {
        let result = client
            .seat_change_with_aliases(
                &query,
                &options.aliases,
                options
                    .stops
                    .unwrap_or_else(|| SeatStops::Loaded(Vec::new())),
            )
            .await;
        if options.json {
            println!("{}", serde_json::to_string_pretty(&result)?);
        } else {
            print!("{}", format_seat_change_result(&result));
            for warning in &result.warnings {
                eprintln!("提示：{warning}");
            }
            for option in &result.options {
                for warning in &option.warnings {
                    eprintln!("提示：{warning}");
                }
            }
        }
    } else {
        let result = client.query_with_aliases(&query, &options.aliases).await;
        if options.json {
            println!("{}", serde_json::to_string_pretty(&result)?);
        } else {
            print!("{}", format_online_result(&result));
            for warning in &result.warnings {
                eprintln!("提示：{warning}");
            }
        }
    }
    Ok(())
}
