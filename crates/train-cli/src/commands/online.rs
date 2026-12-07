use anyhow::{Result, bail};
use train_core::{
    dual_number_aliases, is_iso_date, normalize_online_train_code, online_stops_from_train,
    pick_online_train_with_aliases,
};
use train_host::data::{current_local_date, load_dual_number_aliases, load_search_data};
use train_host::data_source::default_origins;
use train_host::online_consent;
use train_host::{online, snapshots};

use crate::args::OnlineArgs;

pub(crate) fn run_online(args: OnlineArgs) -> Result<()> {
    let train = normalize_online_train_code(&args.train);
    if train.is_empty() {
        bail!("车次需要形如 G1，收到：{}", args.train);
    }
    let date = args.date.unwrap_or_else(current_local_date);
    if !is_iso_date(&date) {
        bail!("date 需要 YYYY-MM-DD，收到：{date}");
    }
    let from = args.from.trim();
    let to = args.to.trim();
    if from.is_empty() || to.is_empty() {
        bail!("online 需要 --from 与 --to");
    }
    let alias_map = load_dual_number_aliases(&args.data_dir);
    let aliases = dual_number_aliases(&alias_map, &train).to_vec();
    let stops = args.seat_change.then(|| {
        match load_search_data(&args.data_dir, Some(&date), args.db.as_deref(), 1) {
            Ok(data) => {
                let stops = pick_online_train_with_aliases(
                    &data.timetable,
                    &train,
                    &aliases,
                    &date,
                    from,
                    to,
                )
                .map(|candidate| online_stops_from_train(&data.timetable, candidate))
                .unwrap_or_default();
                online::SeatStops::Loaded(stops)
            }
            Err(error) => online::SeatStops::Failed(error.to_string()),
        }
    });
    let db_path = snapshots::resolve_snapshot_db(&args.data_dir, args.db.as_deref());
    let cache = if db_path.is_file() {
        match online::SqliteOnlineCache::open(&db_path, jiff::Timestamp::now().as_millisecond()) {
            Ok(cache) => Some(Box::new(cache) as Box<dyn online::OnlineCache>),
            Err(error) => {
                eprintln!("在线缓存不可用（不影响查询）：{error}");
                None
            }
        }
    } else {
        None
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    online_consent::ensure_enabled_sync(&args.data_dir).map_err(anyhow::Error::msg)?;
    let origins = default_origins();
    runtime.block_on(online::run(online::OnlineRunOptions {
        train: &train,
        date: &date,
        from,
        to,
        seat_change: args.seat_change,
        stops,
        aliases,
        cache,
        origins,
        json: args.json,
    }))
}
