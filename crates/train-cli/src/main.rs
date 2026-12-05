use std::process::ExitCode;

use anyhow::Result;
use clap::{
    CommandFactory, FromArgMatches,
    error::{ContextKind, ContextValue, ErrorKind},
};

use args::{Cli, Command};
use commands::{
    run_direct, run_hubs, run_info, run_multi, run_online, run_search, run_snapshots, run_split,
    run_stations, run_stats, run_stops,
};

mod args;
mod commands;
mod output;

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().collect();
    if version_requested(&argv) {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let wants_json = flag_present(&argv, "--json");
    let cli = match Cli::command()
        .bin_name("yizhuan")
        .try_get_matches_from(&argv)
        .and_then(|matches| Cli::from_arg_matches(&matches))
    {
        Ok(cli) => cli,
        Err(error) => {
            if matches!(
                error.kind(),
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
            ) {
                print!("{error}");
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

fn flag_present(argv: &[String], flag: &str) -> bool {
    argv.iter()
        .skip(1)
        .take_while(|arg| arg.as_str() != "--")
        .any(|arg| arg == flag)
}

fn version_requested(argv: &[String]) -> bool {
    flag_present(argv, "--version") || flag_present(argv, "-V")
}

fn parse_error_message(error: &clap::Error) -> String {
    match error.kind() {
        ErrorKind::MissingRequiredArgument => match context_text(error, ContextKind::Usage) {
            Some(usage) => format!("参数个数不对。用法：{}", strip_usage_title(&usage)),
            None => error.to_string().trim().to_string(),
        },
        ErrorKind::ArgumentConflict => conflict_message(error),
        _ => error.to_string().trim().to_string(),
    }
}

fn conflict_message(error: &clap::Error) -> String {
    let (Some(invalid), Some(prior)) = (
        context_text(error, ContextKind::InvalidArg),
        context_text(error, ContextKind::PriorArg),
    ) else {
        return error.to_string().trim().to_string();
    };
    format!(
        "{} 与 {} 只能指定一个",
        flag_name(&prior),
        flag_name(&invalid)
    )
}

fn context_text(error: &clap::Error, kind: ContextKind) -> Option<String> {
    match error.get(kind)? {
        ContextValue::String(text) => Some(text.clone()),
        ContextValue::Strings(texts) => texts.first().cloned(),
        ContextValue::StyledStr(text) => Some(text.to_string()),
        ContextValue::StyledStrs(texts) => texts.first().map(ToString::to_string),
        _ => None,
    }
}

fn strip_usage_title(text: &str) -> &str {
    let text = text.trim();
    text.strip_prefix("Usage:").map(str::trim).unwrap_or(text)
}

fn flag_name(text: &str) -> &str {
    text.split_whitespace().next().unwrap_or(text)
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
