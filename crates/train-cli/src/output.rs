use anyhow::Result;
use serde::Serialize;

pub(crate) fn print_json(value: &impl Serialize) -> Result<()> {
    let text = serde_json::to_string_pretty(value)?;
    println!("{text}");
    Ok(())
}

#[derive(Debug, Serialize)]
pub(crate) struct StatsJson {
    pub(crate) data_version: String,
    pub(crate) service_date: String,
    pub(crate) windowed: bool,
    pub(crate) window_start_date: String,
    pub(crate) as_of_date: String,
    pub(crate) snapshot_dates: Vec<String>,
    pub(crate) trains: usize,
    pub(crate) stations: usize,
    pub(crate) cancelled: usize,
    pub(crate) served_stations: usize,
    pub(crate) warnings: Vec<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct LegJson {
    pub(crate) train_id: usize,
    pub(crate) code: String,
    pub(crate) from: String,
    pub(crate) to: String,
    pub(crate) depart: String,
    pub(crate) arrive: String,
    pub(crate) depart_minutes: i32,
    pub(crate) arrive_minutes: i32,
    pub(crate) service_date: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct JourneyJson {
    pub(crate) duration_minutes: i32,
    pub(crate) transfer_count: usize,
    pub(crate) arrival_day_offset: i32,
    pub(crate) high_speed_legs: usize,
    pub(crate) legs: Vec<LegJson>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HubJson {
    pub(crate) station_id: usize,
    pub(crate) station: String,
    pub(crate) prev_minutes: i32,
    pub(crate) prev_trains: usize,
    pub(crate) next_minutes: i32,
    pub(crate) next_trains: usize,
    pub(crate) total_minutes: i32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HubsJson {
    pub(crate) from: String,
    pub(crate) to: String,
    pub(crate) data_version: String,
    pub(crate) data_date: String,
    pub(crate) data_dir: String,
    pub(crate) count: usize,
    pub(crate) hubs: Vec<HubJson>,
}

#[derive(Debug, Serialize)]
pub(crate) struct CityLegJson {
    pub(crate) from: String,
    pub(crate) to: String,
    pub(crate) minutes: i32,
    pub(crate) start_minutes: i32,
    pub(crate) end_minutes: i32,
}

#[derive(Debug, Serialize)]
pub(crate) struct MultiJourneyJson {
    pub(crate) duration_minutes: i32,
    pub(crate) transfer_count: usize,
    pub(crate) arrival_day_offset: i32,
    pub(crate) high_speed_legs: usize,
    pub(crate) legs: Vec<LegJson>,
    pub(crate) city_legs: Vec<CityLegJson>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MultiJson {
    pub(crate) from: String,
    pub(crate) to: String,
    pub(crate) data_version: String,
    pub(crate) data_date: String,
    pub(crate) data_dir: String,
    pub(crate) truncated: bool,
    pub(crate) stats: String,
    pub(crate) count: usize,
    pub(crate) plans: Vec<MultiJourneyJson>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SplitJson {
    pub(crate) from: String,
    pub(crate) to: String,
    pub(crate) data_version: String,
    pub(crate) data_date: String,
    pub(crate) data_dir: String,
    pub(crate) stats: String,
    pub(crate) count: usize,
    pub(crate) plans: Vec<MultiJourneyJson>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SnapshotWindowJson {
    pub(crate) travel_date: String,
    pub(crate) start: String,
    pub(crate) end: String,
    pub(crate) days: i32,
    pub(crate) dates: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SnapshotPlanEntryJson {
    pub(crate) service_date: String,
    pub(crate) state: String,
    pub(crate) train_count: usize,
    pub(crate) fetched_at: String,
    pub(crate) attempts: i64,
    pub(crate) not_before: i64,
    pub(crate) error: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SnapshotPlanJson {
    pub(crate) db: String,
    pub(crate) window: SnapshotWindowJson,
    pub(crate) entries: Vec<SnapshotPlanEntryJson>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SnapshotSyncWindowJson {
    pub(crate) start: String,
    pub(crate) end: String,
    pub(crate) dates: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SnapshotSyncFailureJson {
    pub(crate) service_date: String,
    pub(crate) status: String,
    pub(crate) message: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SnapshotSyncJson {
    pub(crate) travel_date: String,
    pub(crate) window: SnapshotSyncWindowJson,
    pub(crate) budget: usize,
    pub(crate) refreshed: Vec<String>,
    pub(crate) failed: Vec<SnapshotSyncFailureJson>,
    pub(crate) skipped: Vec<String>,
    pub(crate) remaining: usize,
    pub(crate) identities: usize,
    pub(crate) entries: Vec<SnapshotPlanEntryJson>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SnapshotSummaryJson {
    pub(crate) service_date: String,
    pub(crate) train_count: usize,
    pub(crate) revision: i64,
    pub(crate) status: String,
    pub(crate) fetched_at: String,
    pub(crate) error: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SnapshotDayJson {
    pub(crate) service_date: String,
    pub(crate) status: String,
    pub(crate) source: String,
    pub(crate) data_version: String,
    pub(crate) train_count: usize,
    pub(crate) fetched_at: String,
    pub(crate) error: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SnapshotJobJson {
    pub(crate) service_date: String,
    pub(crate) state: String,
    pub(crate) priority: i64,
    pub(crate) attempts: i64,
    pub(crate) last_error: String,
    pub(crate) not_before: i64,
    pub(crate) created_at: String,
    pub(crate) started_at: String,
    pub(crate) finished_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SnapshotListJson {
    pub(crate) db: String,
    pub(crate) count: usize,
    pub(crate) snapshots: Vec<SnapshotSummaryJson>,
    pub(crate) days: Vec<SnapshotDayJson>,
    pub(crate) jobs: Vec<SnapshotJobJson>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SnapshotPruneJson {
    pub(crate) today: String,
    pub(crate) keep_from: String,
    pub(crate) keep_to: String,
    pub(crate) removed: Vec<String>,
    pub(crate) ledger_rows: usize,
    pub(crate) service_status_rows: usize,
    pub(crate) identity_rows: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TrainStopSyncJson {
    pub(crate) service_date: String,
    pub(crate) train_code: String,
    pub(crate) train_no: String,
    pub(crate) action: String,
    pub(crate) stops: usize,
    pub(crate) revision: i64,
    pub(crate) reason: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StationDepartureJson {
    pub(crate) service_date: String,
    pub(crate) station_name: String,
    pub(crate) station_code: String,
    pub(crate) train_code: String,
    pub(crate) train_no: String,
    pub(crate) dep_min: i32,
    pub(crate) stop_seq: usize,
    pub(crate) cancelled: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StationQueryJson {
    pub(crate) station: String,
    pub(crate) from: String,
    pub(crate) to: String,
    pub(crate) dates: Vec<String>,
    pub(crate) count: usize,
    pub(crate) departures: Vec<StationDepartureJson>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SnapshotStatusJson {
    pub(crate) station: String,
    pub(crate) service_date: String,
    pub(crate) departures: usize,
    pub(crate) budget: usize,
    pub(crate) checked: usize,
    pub(crate) running: usize,
    pub(crate) stopped: usize,
    pub(crate) unknown: usize,
    pub(crate) remaining: usize,
    pub(crate) trains: Vec<SnapshotStatusTrainJson>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SnapshotStatusTrainJson {
    pub(crate) train_code: String,
    pub(crate) status: i64,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DiscoveryAuditSummaryJson {
    pub(crate) runs: i64,
    pub(crate) cached_runs: i64,
    pub(crate) queried: i64,
    pub(crate) candidates: i64,
    pub(crate) missing: i64,
    pub(crate) attempted: i64,
    pub(crate) created: i64,
    pub(crate) updated: i64,
    pub(crate) unchanged: i64,
    pub(crate) skipped: i64,
    pub(crate) skip_no_train_no: i64,
    pub(crate) skip_not_in_sequence: i64,
    pub(crate) skip_sparse_stops: i64,
    pub(crate) skip_other: i64,
    pub(crate) unattributed_skips: i64,
    pub(crate) failed: i64,
    pub(crate) request_failures: i64,
    pub(crate) budget_skipped: i64,
    #[serde(serialize_with = "serialize_write_rate")]
    pub(crate) write_rate: f64,
}

/// 与 TypeScript 的 JSON.stringify 对齐：整数值写作 `0` / `1`，不写成 `0.0`。
fn serialize_write_rate<S>(value: &f64, serializer: S) -> std::result::Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    if value.fract() == 0.0 && value.abs() <= i64::MAX as f64 {
        serializer.serialize_i64(*value as i64)
    } else {
        serializer.serialize_f64(*value)
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DiscoveryAuditJson {
    pub(crate) service_date: String,
    pub(crate) from_station: String,
    pub(crate) to_station: String,
    pub(crate) source: String,
    pub(crate) runs: i64,
    pub(crate) cached_runs: i64,
    pub(crate) queried: i64,
    pub(crate) candidates: i64,
    pub(crate) missing: i64,
    pub(crate) attempted: i64,
    pub(crate) created: i64,
    pub(crate) updated: i64,
    pub(crate) unchanged: i64,
    pub(crate) skipped: i64,
    pub(crate) skip_no_train_no: i64,
    pub(crate) skip_not_in_sequence: i64,
    pub(crate) skip_sparse_stops: i64,
    pub(crate) skip_other: i64,
    pub(crate) failed: i64,
    pub(crate) request_failures: i64,
    pub(crate) budget_skipped: i64,
    pub(crate) last_remaining: i64,
    pub(crate) last_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DiscoveryPlanEffectRowJson {
    pub(crate) service_date: String,
    pub(crate) from_station: String,
    pub(crate) to_station: String,
    pub(crate) runs: i64,
    pub(crate) plans_before: i64,
    pub(crate) plans_after: i64,
    pub(crate) plans_added: i64,
    pub(crate) improved_runs: i64,
    pub(crate) unchanged_runs: i64,
    pub(crate) last_at: String,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DiscoveryPlanEffectSummaryJson {
    pub(crate) runs: i64,
    pub(crate) plans_before: i64,
    pub(crate) plans_after: i64,
    pub(crate) plans_added: i64,
    pub(crate) improved_runs: i64,
    pub(crate) unchanged_runs: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DiscoveryPlanEffectJson {
    pub(crate) count: usize,
    pub(crate) runs: i64,
    pub(crate) plans_before: i64,
    pub(crate) plans_after: i64,
    pub(crate) plans_added: i64,
    pub(crate) improved_runs: i64,
    pub(crate) unchanged_runs: i64,
    pub(crate) rows: Vec<DiscoveryPlanEffectRowJson>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DiscoveryStatsJson {
    pub(crate) data_dir: String,
    pub(crate) db: String,
    pub(crate) from: String,
    pub(crate) to: String,
    pub(crate) station: String,
    pub(crate) count: usize,
    pub(crate) summary: DiscoveryAuditSummaryJson,
    pub(crate) rows: Vec<DiscoveryAuditJson>,
    pub(crate) plan_effect: DiscoveryPlanEffectJson,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DiscoverySkipJson {
    pub(crate) train_code: String,
    pub(crate) reason: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DiscoverJson {
    pub(crate) data_dir: String,
    pub(crate) db: String,
    pub(crate) cache_dir: String,
    pub(crate) service_date: String,
    pub(crate) from: String,
    pub(crate) to: String,
    pub(crate) reason: String,
    pub(crate) cached: bool,
    pub(crate) queried: usize,
    pub(crate) candidates: usize,
    pub(crate) missing: usize,
    pub(crate) remaining: usize,
    pub(crate) attempted: usize,
    pub(crate) created: usize,
    pub(crate) updated: usize,
    pub(crate) unchanged: usize,
    pub(crate) failed: usize,
    pub(crate) budget_skipped: usize,
    pub(crate) request_failed: bool,
    pub(crate) skipped: Vec<DiscoverySkipJson>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SnapshotIdentityJson {
    pub(crate) data_dir: String,
    pub(crate) db: String,
    pub(crate) service_date: String,
    pub(crate) budget: usize,
    pub(crate) station_codes: usize,
    pub(crate) verified_trains: usize,
    pub(crate) identified_before: usize,
    pub(crate) found: usize,
    pub(crate) identified_after: usize,
    pub(crate) linked_statuses: usize,
    pub(crate) missing: usize,
}
