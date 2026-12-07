//! 列车中转查询的纯领域核心：不依赖文件、网络、数据库或 UI。
//!
//! 搜索、时刻表和快照逻辑已从 TypeScript 版本移植完成，并用同一批 fixture
//! 做过对照。

pub mod account;
pub mod city_link;
pub mod dated_snapshots;
pub mod dual_numbers;
pub mod hub_recommend;
pub mod journey_filter;
pub mod journey_view;
pub mod lulutong;
pub mod manual_stops;
pub mod multi_transfer;
pub mod online;
pub mod platform;
pub mod product_search;
pub mod search;
pub mod search_modes;
pub mod search_request;
pub mod seat_rules;
pub mod segment_split;
pub mod service_calendar;
pub mod snapshot_commit;
pub mod snapshot_identity;
pub mod snapshot_ledger;
pub mod snapshot_retention;
pub mod snapshot_sync;
pub mod station_codes;
pub mod station_departure;
pub mod temp_supplement;
pub mod text;
pub mod timetable;
pub mod train_discovery;
pub mod train_override;
pub mod train_sync;
pub mod types;

pub use account::{
    ACCOUNT_TRIP_DISCLAIMER, ACCOUNT_TRIP_MAX_ONLINE_CHECKS, ACCOUNT_TRIP_MIN_TRANSFER_MINUTES,
    AccountTripCheck, AccountTripReminder, AccountTripSegment, ParsedUpcomingTrips,
    build_trip_reminders, parse_upcoming_orders, trip_check_key,
};
pub use dated_snapshots::{
    SnapshotMeta, SnapshotRecord, SnapshotSchedule, SnapshotSource, SnapshotStop, add_days_iso,
    apply_overrides_to_schedules, count_timetable_trains, days_between_iso, is_iso_date,
    load_window, load_window_from_source, load_window_from_source_with_manual_stops,
    load_window_with_manual_stops, materialize_snapshot_text, nearest_snapshot_date,
    parse_snapshot_schedules,
};
pub use dual_numbers::{dual_number_aliases, parse_dual_numbers_text};
pub use hub_recommend::{
    HUB_RECOMMEND_LIMIT, HubRecommendOptions, HubRecommendation, HubRecommender,
    hub_recommendation_text,
};
pub use journey_view::{
    JourneyCityLine, JourneyLegLine, JourneyView, JourneyViewHeader, JourneyViewLine,
    JourneyViewOptions, build_journey_view, journey_tight_transfer_text, journey_view_line_text,
    journey_view_text,
};
pub use lulutong::{
    CancellationRule, SHI_GANG_COORDS, SHI_GANG_NAMES, StationFileUpdate, TYPE_ORDER,
    TimetableRecord, build_dual_numbers_text, build_timetable_text, count_timetable_file_trains,
    expand_train_display_names, is_newer_version, mark_cancelled, parse_all_buckets,
    read_cancellations, read_index_file, read_rule_file, rule_runs_on_date, try_parse_date,
    update_station_files,
};
pub use manual_stops::{
    MANUAL_STOPS_FILE, ManualApplyResult, ManualStop, apply_manual_stops, find_manual_trains,
    load_manual_stops, parse_manual_clock, save_manual_stops_text,
};
pub use multi_transfer::{
    MultiOptions, MultiResult, MultiTransferSearch, TailBanRule, parse_multi_bans,
};
pub use online::{
    ONLINE_BATCH_MAX_SEGMENTS, OnlineAvailability, OnlineEnhancementResult, OnlinePunctuality,
    OnlineQuery, OnlineSeatStop, ParsedTicketRow, SeatChangeOption, SeatChangeResult,
    SeatChangeSegment, SeatDiscount, TicketPrice, TicketSeat, attach_discounts, attach_prices,
    dedupe_online_queries, find_station_code, format_online_result, format_seat_change_result,
    normalize_left_ticket_path, normalize_online_station_name, normalize_online_train_code,
    online_query_key, online_stops_from_train, parse_left_ticket_init, parse_online_batch_payload,
    parse_online_query, parse_price_value, parse_punctuality_value, parse_seat_discounts,
    parse_station_name_script, parse_ticket_payload, parse_ticket_payload_with_aliases,
    parse_ticket_price_payload, parse_ticket_row, parse_train_status_payload, pick_online_train,
    pick_online_train_with_aliases, seat_available, split_stop_candidates, stop_day_offset,
};
pub use platform::{PLATFORM_HEADER_LINES, parse_platform_dat};
pub use product_search::{
    MAX_CANDIDATE_NAMES, MAX_STOPPED_SCHEDULES, SearchExtras, SearchMode, SearchOutcome,
    StoppedVerifier, apply_offline_cancellations, collect_journey_codes,
    collect_journey_codes_by_day, filter_stopped, search_product, search_product_set,
};
pub use search::{
    OriginSearchTiming, SearchOptions, SearchResult, SearchSetExecution, SearchSetReport,
    direct_search, resolve_station, search_max_workers, search_set_with_report, search_with_stats,
};
pub use search_modes::{
    DESKTOP_PROFILE, MOBILE_PROFILE, PerfProfile, TightTransfers, build_multi_options,
    build_split_options, format_mode_result, format_result, min_transfer_gap,
};
pub use search_request::{PRODUCT_MAX_TRANSFERS, SearchRequest, SearchRequestError};
pub use seat_rules::SeatRules;
pub use segment_split::{SegmentSplitSearch, SplitOptions, SplitResult, is_high_speed};
pub use snapshot_commit::{
    RunStatus, ServiceStatusRecord, SnapshotDraft, SnapshotWriteOptions, StagedSnapshotCommit,
    TrainIdentityRecord, identity_source_priority, is_valid_train_no,
    service_status_source_priority,
};
pub use snapshot_identity::{
    enrich_snapshot_identity, snapshot_content_hash, station_key_of,
    strip_snapshot_identity_metadata, train_no_of,
};
pub use snapshot_ledger::{
    DEFAULT_SNAPSHOT_MAX_ATTEMPTS, DEFAULT_SNAPSHOT_TTL_MS, RefreshJobRow, RefreshJobState,
    ServiceDayRow, ServiceDayStatus, SnapshotPlanEntry, SnapshotPlanState, SnapshotWindow,
    failure_status, is_fresh, plan_snapshot_dates, retry_delay_ms, should_enqueue,
    snapshot_priority, snapshot_window,
};
pub use snapshot_retention::{
    DEFAULT_KEEP_MIN_SNAPSHOTS, DEFAULT_KEEP_PAST_DAYS, KEEP_FUTURE_ALL, RetentionOptions,
    RetentionPlan, plan_retention,
};
pub use snapshot_sync::{
    SnapshotMaterializer, SnapshotPlanResult, SnapshotRefreshFailure, SnapshotRunReport,
    SnapshotSyncReport, SnapshotSyncStore, SnapshotSynchronizer, TrainIdentityFiller,
    UpdateFailure, UpdateOutcome,
};
pub use station_codes::{
    is_telecode, normalize_station_name, parse_station_city_index, parse_station_name_index,
};
pub use station_departure::{
    StationDeparture, index_station_name, parse_station_departures, parse_train_terminals,
};
pub use temp_supplement::{
    BIG_SCREEN_STATION_LIMIT, MAX_USER_PAIRS, REGION_PRIORITY_PREFIXES, TRANSFER_CANDIDATE_LIMIT,
    TempSupplementPlan, USER_STATION_LIMIT, UserStationPair, build_user_pairs,
    collect_user_stations, is_region_priority_station, merge_missing_user_stations,
    order_stations_by_user_first, plan_temp_supplement,
};
pub use text::{format_duration, format_hm, format_hm_with_day, parse_hm, split_lines};
pub use timetable::{is_valid_coordinate, normalize_service_date};
pub use train_discovery::{
    DEFAULT_DISCOVERY_BUDGET, DEFAULT_DISCOVERY_TTL_MS, DEFAULT_TRANSFER_MAX_HUBS,
    DEFAULT_TRANSFER_MAX_JOURNEYS, DISCOVERY_AUDIT_SOURCE, DISCOVERY_CACHE_NAMESPACE,
    DiscoverCandidate, DiscoverTransferOptions, DiscoverTransferResult, DiscoverWindowOptions,
    DiscoverWindowResult, DiscoveredTrain, DiscoveryAuditDelta, DiscoveryBudgetPlan,
    DiscoveryCache, DiscoveryCandidatePlan, DiscoveryCoverage, DiscoveryPlanEffectDelta,
    DiscoverySkip, DiscoverySkipReason, DiscoveryStatsSink, DiscoverySyncTally, StationBoardResult,
    TransferTarget, classify_discovery_skip_reason, collect_transfer_targets,
    discover_transfer_segments, discover_window_trains, discovery_audit_delta, discovery_notice,
    discovery_selection_reason, empty_discovery_result, filter_cached_candidates,
    plan_board_candidates, plan_discovery_budget,
};
pub use train_override::{
    TrainOverride, TrainStopLine, align_train_stop_names, apply_train_overrides, build_train_block,
    normalize_train_block, parse_train_block_stops, parse_train_stop_lines, read_train_block,
    same_train_stops,
};
pub use train_sync::{
    TrainStopOverride, TrainStopStore, TrainStopSyncAction, TrainStopSyncOptions,
    TrainStopSyncResult, sync_train_stops,
};
pub use types::{
    CityLeg, CityLink, CityLinkSource, Journey, Leg, SequenceItem, Station, Stop, Timetable, Train,
};

/// 返回核心 crate 的版本，供 CLI 和 FFI 层做启动自检。
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposes_package_version() {
        assert_eq!(version(), "0.1.0");
    }
}
