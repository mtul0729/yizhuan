/**
 * 服务端 / CLI 数据层入口：只允许 Node / Bun 运行时引入。
 * 浏览器只使用主入口 `@train-transfer/core` 的类型与纯函数。
 */
export { NodeBridge } from './nodeBridge';
export type { NodeBridgePaths } from './nodeBridge';
export {
  DEFAULT_SNAPSHOT_MAX_ATTEMPTS,
  DEFAULT_SNAPSHOT_TTL_MS,
  SnapshotLedger,
  planSnapshotDates,
  retryDelayMs,
  snapshotWindow,
} from './snapshotLedger';
export type {
  RefreshJobRow,
  RefreshJobState,
  ServiceDayRow,
  ServiceDayStatus,
  SnapshotPlanEntry,
  SnapshotPlanState,
  SnapshotWindow,
} from './snapshotLedger';
export { SnapshotSynchronizer } from './snapshotSync';
export type {
  SnapshotInventory,
  SnapshotPlanResult,
  SnapshotPruneReport,
  SnapshotRefreshFailure,
  SnapshotRetentionOptions,
  SnapshotSyncReport,
  SnapshotSynchronizerOptions,
} from './snapshotSync';
export { SnapshotWorkspace } from './snapshotWorkspace';
export type {
  SnapshotWorkspaceOptions,
  SnapshotWorkspaceSynchronizerOptions,
} from './snapshotWorkspace';
export { SnapshotPrewarmer } from './prewarm';
export type { SnapshotPrewarmerOptions } from './prewarm';
export { SearchRunner } from './searchRun';
export type {
  SearchRunDiscoveryPort,
  SearchRunEngine,
  SearchRunRequest,
  SearchRunResult,
  SearchRunnerOptions,
  SearchRunSnapshotPort,
  SearchRunSyncPolicy,
  SearchRunSyncResult,
  SearchRunSyncStatus,
} from './searchRun';
export { createSearchDiscovery } from './searchDiscovery';
export type { SearchDiscoveryOptions } from './searchDiscovery';
export {
  defaultPlannerCacheDbPath,
  defaultSnapshotDbPath,
  defaultUpdateCacheDir,
  stateDataDir,
} from './paths';
export { SqliteSnapshotStore } from './snapshotStore';
export {
  parseStationDepartures,
  replaceStationDepartures,
  SqliteStationDepartureStore,
} from './stationDepartureStore';
export type {
  StationDepartureQuery,
  StationDepartureRecord,
} from './stationDepartureStore';
export { SqliteServiceStatusStore } from './serviceStatusStore';
export { StagedSnapshotCommit } from './snapshotCommit';
export type { SnapshotCommitOptions } from './snapshotCommit';
export {
  SNAPSHOTS_SCHEMA_VERSION,
  hashSnapshotText,
  openSnapshotsDb,
} from './snapshotsDb';
export { SqliteJsonCache } from './upstreamCache';
export type { JsonCacheStore, SqliteJsonCacheOptions } from './upstreamCache';
export {
  DEFAULT_FRONTIER_CACHE_MAX_BYTES,
  DEFAULT_FRONTIER_CACHE_MAX_ROWS,
  DEFAULT_PLANNER_CACHE_MAX_ROWS,
  DEFAULT_PLANNER_CACHE_TTL_MS,
  SqlitePlannerCache,
} from './plannerCache';
export type { SqlitePlannerCacheOptions } from './plannerCache';
export { SqliteTrainOverrideStore } from './trainOverrideStore';
export type {
  TrainOverrideRecord,
  TrainOverrideWriteResult,
} from './trainOverrideStore';
export { syncTrainStops } from './trainSync';
export type {
  TrainStopSyncAction,
  TrainStopSyncOptions,
  TrainStopSyncResult,
} from './trainSync';
export {
  DEFAULT_DISCOVERY_BUDGET,
  DEFAULT_DISCOVERY_TTL_MS,
  DEFAULT_TRANSFER_MAX_HUBS,
  DEFAULT_TRANSFER_MAX_JOURNEYS,
  DISCOVERY_AUDIT_SOURCE,
  DISCOVERY_CACHE_NAMESPACE,
  collectTransferTargets,
  discoveryNotice,
  discoverTransferSegments,
  discoverWindowTrains,
} from './trainDiscovery';
export type {
  DiscoverCandidate,
  DiscoverTransferOptions,
  DiscoverTransferResult,
  DiscoverWindowOptions,
  DiscoverWindowResult,
  TransferTarget,
} from './trainDiscovery';
export {
  SqliteDiscoveryStatsStore,
} from './discoveryStatsStore';
export type {
  DiscoveryAuditDelta,
  DiscoveryAuditRecord,
  DiscoveryPlanEffectDelta,
  DiscoveryPlanEffectRecord,
  DiscoverySkipReason,
  DiscoveryStatsFilter,
  DiscoveryStatsSink,
} from './discoveryStatsStore';
export {
  importStationCodesFromRuntime,
  SqliteIdentityStore,
} from './identityStore';
export { SqliteProvenanceStore } from './provenanceStore';
export type {
  ProvenanceFilter,
  ProvenanceRecordResult,
  ProvenanceSummaryRow,
} from './provenanceStore';
