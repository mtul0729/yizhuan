use std::error::Error as _;
use std::process::ExitCode;

use anyhow::Result;
use clap::{
    CommandFactory, FromArgMatches,
    builder::BoolishValueParser,
    error::{ContextKind, ErrorKind},
};

use args::{Cli, Command};
use commands::{
    run_api, run_data, run_data_check, run_direct, run_hubs, run_info, run_multi, run_online,
    run_provenance, run_search, run_snapshots, run_split, run_stations, run_stats, run_stops,
    run_update,
};
use error::{ErrorCode, report};

mod args;
mod commands;
mod error;
mod output;
mod runtime;

fn main() -> ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let argv: Vec<String> = std::env::args().collect();
    let cli = match command()
        .try_get_matches_from(&argv)
        .and_then(|matches| Cli::from_arg_matches(&matches))
    {
        Ok(cli) => cli,
        Err(error) => {
            if error.kind() == ErrorKind::DisplayHelp {
                print!("{error}");
                return ExitCode::SUCCESS;
            }
            if error.kind() == ErrorKind::DisplayVersion {
                println!("{}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            let (message, usage) = parse_error(&error);
            return report(
                ErrorCode::InvalidArgs,
                &message,
                usage.as_deref(),
                error::env_json_enabled(),
            );
        }
    };
    let json = cli.command.json();
    let result: Result<ExitCode> = match cli.command {
        Command::Search(args) => run_search(args).map(|_| ExitCode::SUCCESS),
        Command::Stations(args) => run_stations(args).map(|_| ExitCode::SUCCESS),
        Command::Info(args) => run_info(args).map(|_| ExitCode::SUCCESS),
        Command::Stops(args) => run_stops(args).map(|_| ExitCode::SUCCESS),
        Command::Stats(args) => run_stats(args).map(|_| ExitCode::SUCCESS),
        Command::Direct(args) => run_direct(args).map(|_| ExitCode::SUCCESS),
        Command::Multi(args) => run_multi(args).map(|_| ExitCode::SUCCESS),
        Command::Split(args) => run_split(args).map(|_| ExitCode::SUCCESS),
        Command::Hubs(args) => run_hubs(args).map(|_| ExitCode::SUCCESS),
        Command::Online(args) => run_online(args).map(|_| ExitCode::SUCCESS),
        Command::Snapshots(args) => run_snapshots(args),
        Command::Update(args) => run_update(args),
        Command::DataCheck(args) => run_data_check(args),
        Command::Data(args) => run_data(args),
        Command::Provenance(args) => run_provenance(args).map(|_| ExitCode::SUCCESS),
        Command::Api(args) => run_api(args),
    };
    match result {
        Ok(code) => code,
        Err(message) => report(ErrorCode::CommandFailed, &message.to_string(), None, json),
    }
}

fn command() -> clap::Command {
    attach_json_env(Cli::command().bin_name("yizhuan"))
}

fn attach_json_env(mut command: clap::Command) -> clap::Command {
    if command.get_arguments().any(|arg| arg.get_id() == "json") {
        command = command.mut_arg("json", |arg| {
            arg.env("YIZHUAN_JSON")
                .value_parser(BoolishValueParser::new())
        });
    }
    command.mut_subcommands(attach_json_env)
}

fn parse_error(error: &clap::Error) -> (String, Option<String>) {
    let usage = error.get(ContextKind::Usage).map(ToString::to_string);
    (parse_error_message(error), usage)
}

fn parse_error_message(error: &clap::Error) -> String {
    let context = |kind| error.get(kind).map(ToString::to_string);
    match error.kind() {
        ErrorKind::MissingRequiredArgument => "缺少必需参数".to_string(),
        ErrorKind::ArgumentConflict => {
            match (
                context(ContextKind::PriorArg),
                context(ContextKind::InvalidArg)
                    .or_else(|| context(ContextKind::InvalidSubcommand)),
            ) {
                (Some(prior), Some(invalid)) => format!("{prior} 与 {invalid} 只能指定一个"),
                _ => "参数冲突".to_string(),
            }
        }
        ErrorKind::InvalidValue | ErrorKind::ValueValidation => {
            match (
                context(ContextKind::InvalidArg),
                context(ContextKind::InvalidValue),
            ) {
                (Some(arg), Some(value)) => match error.source() {
                    Some(source) => format!("参数 {arg} 的值 {value} 不合法：{source}"),
                    None => format!("参数 {arg} 的值 {value} 不合法"),
                },
                _ => "参数值不合法".to_string(),
            }
        }
        ErrorKind::UnknownArgument => context(ContextKind::InvalidArg)
            .map(|arg| format!("未知参数：{arg}"))
            .unwrap_or_else(|| "未知参数".to_string()),
        ErrorKind::InvalidSubcommand => context(ContextKind::InvalidSubcommand)
            .map(|sub| format!("未知子命令：{sub}"))
            .unwrap_or_else(|| "未知子命令".to_string()),
        ErrorKind::MissingSubcommand => context(ContextKind::InvalidSubcommand)
            .map(|parent| format!("{parent} 后缺少子命令"))
            .unwrap_or_else(|| "缺少子命令".to_string()),
        ErrorKind::TooManyValues => match context(ContextKind::InvalidArg) {
            Some(arg) => format!("参数 {arg} 的值过多"),
            None => "参数值过多".to_string(),
        },
        ErrorKind::TooFewValues => match context(ContextKind::InvalidArg) {
            Some(arg) => format!("参数 {arg} 的值过少"),
            None => "参数值过少".to_string(),
        },
        ErrorKind::WrongNumberOfValues => match context(ContextKind::InvalidArg) {
            Some(arg) => format!("参数 {arg} 的值个数不对"),
            None => "参数值个数不对".to_string(),
        },
        ErrorKind::NoEquals => context(ContextKind::InvalidArg)
            .map(|arg| format!("参数 {arg} 需要用等号传值"))
            .unwrap_or_else(|| "参数需要用等号传值".to_string()),
        _ => "参数不合法".to_string(),
    }
}

#[cfg(test)]
mod tests;
