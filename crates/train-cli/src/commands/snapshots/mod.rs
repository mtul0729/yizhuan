mod ledger;
mod query;
mod render;
mod shared;
mod sync;

use std::process::ExitCode;

use anyhow::Result;

use crate::args::{SnapshotsArgs, SnapshotsCommand};

use ledger::run_snapshot_prune;
use query::{
    run_snapshot_discover, run_snapshot_discovery_stats, run_snapshot_identity, run_snapshot_plan,
    run_snapshot_station, run_snapshot_status, run_snapshot_train,
};
use render::run_snapshot_render;
use sync::run_snapshot_sync;

pub(crate) fn run_snapshots(args: SnapshotsArgs) -> Result<ExitCode> {
    match args.command {
        SnapshotsCommand::Plan(args) => run_snapshot_plan(args).map(|_| ExitCode::SUCCESS),
        SnapshotsCommand::Sync(args) => run_snapshot_sync(args),
        SnapshotsCommand::Enqueue(args) => {
            ledger::run_snapshot_enqueue(args).map(|_| ExitCode::SUCCESS)
        }
        SnapshotsCommand::List(args) => ledger::run_snapshot_list(args).map(|_| ExitCode::SUCCESS),
        SnapshotsCommand::Prune(args) => run_snapshot_prune(args).map(|_| ExitCode::SUCCESS),
        SnapshotsCommand::Render(args) => run_snapshot_render(args).map(|_| ExitCode::SUCCESS),
        SnapshotsCommand::Train(args) => run_snapshot_train(args),
        SnapshotsCommand::Station(args) => run_snapshot_station(args),
        SnapshotsCommand::Status(args) => run_snapshot_status(args),
        SnapshotsCommand::DiscoveryStats(args) => run_snapshot_discovery_stats(args),
        SnapshotsCommand::Discover(args) => run_snapshot_discover(args),
        SnapshotsCommand::Identity(args) => run_snapshot_identity(args),
    }
}
