use std::process::ExitCode;

use anyhow::Result;
use clap::Parser;

use args::{Cli, Command};
use commands::{run_direct, run_hubs, run_multi, run_online, run_snapshots, run_split, run_stats};

mod args;
mod commands;
mod output;

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result: Result<ExitCode> = match cli.command {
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
            eprintln!("错误：{message}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests;
