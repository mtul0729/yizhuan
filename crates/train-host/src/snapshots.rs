//! SQLite 快照与账本适配：数据库访问只留在 CLI 外壳，核心只接收记录。

mod departures;
mod discovery;
mod identity;
mod identity_fill;
mod ledger;
mod paths;
mod read;
mod schema;
mod shared;
mod source;
mod state_bundle;

pub use departures::{SqliteStationDepartureStore, StationDepartureQuery, StationDepartureRow};
pub use discovery::{
    DiscoveryAuditRecord, DiscoveryPlanEffectRecord, DiscoveryStatsFilter,
    SqliteDiscoveryStatsStore, SqliteJsonCache,
};
pub use identity::{SqliteIdentityStore, import_station_codes_from_runtime};
pub use identity_fill::{DEFAULT_IDENTITY_BUDGET, IdentityFiller};
pub use ledger::{PruneCounts, ServiceStatusCoverage, SnapshotSummary, SqliteSnapshotLedger};
pub use paths::{resolve_snapshot_db, state_data_dir};
pub use read::{
    SnapshotNearestView, SnapshotReadError, SnapshotRecordView, SnapshotWindowView, WindowQuery,
    read_nearest, read_window,
};
pub use schema::{SNAPSHOTS_SCHEMA_VERSION, open_snapshots_db, open_snapshots_db_read_only};
pub use source::SqliteSnapshotSource;
pub use state_bundle::{
    BUNDLE_SCHEMA_VERSION, BundleKind, BundleManifest, BundleTable, ConflictSelector, DiffCounts,
    DiffEntry, DiffStatus, DiffSummary, DiffTable, ExportOptions, ExportSummary, ImportOptions,
    ImportSummary, MergeOptions, MergeSummary, PackageImportSummary, diff_bundle, export_bundle,
    import_bundle, import_package, merge_bundle,
};

#[cfg(test)]
mod tests;
