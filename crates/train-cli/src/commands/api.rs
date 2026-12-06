use std::process::ExitCode;

use anyhow::Result;
use train_host::api_audit::{self, AuditOptions};
use train_host::data::resolve_writable_data_dir;
use train_host::data_source::load_cached_origins;
use train_host::online::HttpTransport;

use crate::args::{ApiArgs, ApiCommand};
use crate::output::print_json;

pub(crate) fn run_api(args: ApiArgs) -> Result<ExitCode> {
    match args.command {
        ApiCommand::Check(args) => {
            let defaults = AuditOptions::default();
            let data_dir = resolve_writable_data_dir(None)?;
            let origins = load_cached_origins(&data_dir).map_err(anyhow::Error::msg)?;
            let options = AuditOptions {
                train: args.train,
                date: args.date.unwrap_or(defaults.date),
                from: args.from,
                to: args.to,
                timeout_ms: args.timeout_ms,
                include_account: args.include_account,
                strict: args.strict,
                baseline_path: args.baseline,
                update_baseline: args.update_baseline,
                origins,
            };
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            let run = runtime.block_on(api_audit::run(&HttpTransport, &options))?;
            if args.json {
                print_json(&run.report)?;
            } else {
                print!("{}", api_audit::format_report(&run.report));
            }
            Ok(if run.report.ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            })
        }
    }
}
