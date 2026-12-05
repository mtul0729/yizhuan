use std::process::ExitCode;

use anyhow::Result;
use clap::{
    CommandFactory, FromArgMatches,
    error::{ContextKind, ErrorKind},
};

use args::{Cli, Command};
use commands::{
    run_data_check, run_direct, run_hubs, run_info, run_multi, run_online, run_provenance,
    run_search, run_snapshots, run_split, run_stations, run_stats, run_stops, run_update,
};

mod args;
mod commands;
mod output;

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().collect();
    let wants_json = argv.iter().any(|arg| arg == "--json");
    let cli = match Cli::command()
        .bin_name("yizhuan")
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
            let message = parse_error_message(&error);
            if wants_json {
                print_error_json(&message);
            } else {
                eprintln!("错误：{message}");
            }
            return ExitCode::from(2);
        }
    };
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
        Command::Provenance(args) => run_provenance(args).map(|_| ExitCode::SUCCESS),
    };
    match result {
        Ok(code) => code,
        Err(message) => {
            if wants_json {
                print_error_json(&message.to_string());
            } else {
                eprintln!("错误：{message}");
            }
            ExitCode::FAILURE
        }
    }
}

fn parse_error_message(error: &clap::Error) -> String {
    match error.kind() {
        ErrorKind::MissingRequiredArgument => error
            .get(ContextKind::Usage)
            .map(|usage| {
                format!(
                    "参数个数不对。{}",
                    usage.to_string().replacen("Usage: ", "用法：", 1)
                )
            })
            .unwrap_or_else(|| error.to_string().trim().to_string()),
        ErrorKind::ArgumentConflict => match (
            error.get(ContextKind::PriorArg),
            error.get(ContextKind::InvalidArg),
        ) {
            (Some(prior), Some(invalid)) => format!("{prior} 与 {invalid} 只能指定一个"),
            _ => error.to_string().trim().to_string(),
        },
        _ => error.to_string().trim().to_string(),
    }
}

fn print_error_json(message: &str) {
    let value = serde_json::json!({ "ok": false, "error": message });
    match serde_json::to_string_pretty(&value) {
        Ok(text) => println!("{text}"),
        Err(_) => println!("{{\"ok\":false,\"error\":\"未知错误\"}}"),
    }
}

#[cfg(test)]
mod tests;
