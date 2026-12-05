/** 公共 API 门面：三端只依赖本文件。 */
export type {
  Capabilities, HttpRequest, HttpResponse,
} from './bridge';
export { httpGet, httpPost } from './bridge';

/** 有构造函数的 class 必须值导出：三端会在运行时 new 这些构造器。 */
export {
  Station, Train, SearchOptions, Journey, MultiOptions, SplitOptions,
  isLeg, isCityLeg, DESKTOP_PROFILE, MOBILE_PROFILE, RunStatus,
} from './types';
/** 纯接口 / 类型别名保持 type 导出，不产生运行时代码。 */
export type {
  CityLink, Leg, CityLeg, SequenceItem, BanRule, PerfProfile,
  SearchOutcome, HubRecommendation, CityLinkSource, UpdateOutcome,
  UpdateFailure,
  DiscoveredTrain, ManualStop, ManualApplyResult,
  TimetableRecord,
} from './types';

export {
  parseHm, formatHm, formatHmWithDay, formatDuration, haversine,
  normalizeTrainCode, joinPath, splitLines, joinLines, isoDate, slashDate, todayLocalIso,
} from './text';

export { AppSettings } from './settings';
export type { PlatformBridge } from './bridge';

export { TimetableData, TimetableLoader, isValidCoordinate } from './timetable';
export {
  DATA_MANIFEST_SCHEMA_VERSION,
  parseDataManifest,
  loadDataManifest,
  checkManifestVersion,
  readTimetableHeader,
} from './dataManifest';
export type { DataManifest, DataManifestFile, ManifestValidation } from './dataManifest';
export {
  BUNDLED_DATA_FILES,
  DATA_FILES,
  DATA_MANIFEST_FILE,
  MANIFEST_DATA_FILES,
  OPTIONAL_DATA_FILES,
  SEED_SYNC_DATA_FILES,
  UPDATE_REQUIRED_DATA_FILES,
  USER_EDITABLE_DATA_FILES,
} from './dataFiles';
export type { DataFileRole, DataFileSpec } from './dataFiles';
export {
  addDaysIso,
  daysBetweenIso,
  isIsoDate,
  normalizeServiceDate,
} from './datedSnapshots';
export type {
  SnapshotMeta,
  SnapshotRecord,
  SnapshotSource,
  SnapshotWriteOptions,
  SnapshotWriter,
} from './snapshotSource';
export {
  DEFAULT_SERVICE_STATUS_TTL_MS,
  DEFAULT_SERVICE_STATUS_UNKNOWN_TTL_MS,
  isFreshServiceStatus,
} from './serviceStatus';
export type {
  ServiceStatusCoverage,
  ServiceStatusRecord,
  ServiceStatusStore,
} from './serviceStatus';
export {
  normalizeStationName,
  parseStationNameIndex,
} from './stationCodes';
export {
  applyTrainOverrides,
  isTrainCodeLine,
  normalizeTrainBlock,
  parseTrainBlockStops,
  parseTrainStopLines,
  readTrainBlock,
} from './trainOverride';
export type { TrainOverrideLike, TrainStopLine } from './trainOverride';
export type {
  IdentityCoverage,
  StationIdentityRecord,
  TrainIdentityRecord,
  TrainIdentityWriter,
} from './identity';
export { identitySourcePriority } from './identity';
export {
  PROVENANCE_PRIORITY_AUTO,
  PROVENANCE_PRIORITY_LOCAL,
  PROVENANCE_PRIORITY_LULUTONG,
  PROVENANCE_PRIORITY_MANUAL,
  PROVENANCE_PRIORITY_OFFICIAL,
  PROVENANCE_PRIORITY_UNKNOWN,
  buildDerivedProvenance,
  cityLinkSourceLabel,
  cityLinkSourcePriority,
} from './provenance';
export type {
  DerivedProvenanceBuild,
  DerivedProvenanceKind,
  DerivedProvenanceRecord,
} from './provenance';
export { CityLinkBuilder } from './cityLink';
export { SeatRules } from './seatRules';
export { ManualStopStore } from './manualStops';
export { PlatformStore } from './platform';

export { Planner, JourneyFormatter } from './planner';
export type {
  PlanProfile,
  PlannerCacheStats,
  SearchResult,
} from './planner';
export { PLANNER_CACHE_VERSION, seatRulesCacheKey, timetableCacheKey } from './plannerCache';
export type { CachedPlanResult, PlannerResultCache } from './plannerCache';
export { FRONTIER_CACHE_VERSION } from './plannerFrontier';
export type { PlannerFrontierCache } from './plannerFrontier';
export {
  buildJourneyView,
  journeyHeaderText,
  journeyTightTransferText,
  journeyViewLineText,
  journeyViewText,
} from './journeyView';
export type {
  JourneyArriveLine,
  JourneyCityLine,
  JourneyLegLine,
  JourneyTightTransfer,
  JourneyView,
  JourneyViewHeader,
  JourneyViewLine,
  JourneyViewOptions,
  JourneyWaitLine,
} from './journeyView';
export { MultiTransferSearch } from './multiTransfer';
export type { MultiResult } from './multiTransfer';
export { SegmentSplitSearch } from './segmentSplit';
export type { SplitResult } from './segmentSplit';
export { SearchModes } from './searchModes';
export { HubRecommender, HUB_RECOMMEND_LIMIT, hubRecommendationText } from './hubRecommend';
export type { HubRecommendOptions } from './hubRecommend';
export { ServiceCalendar } from './serviceCalendar';
export {
  REGION_PRIORITY_PREFIXES, BIG_SCREEN_STATION_LIMIT,
  isRegionPriorityStation, orderStationsByRegion,
} from './regionPriority';
export {
  buildUserPairs, collectUserStations, orderStationsByUserFirst, mergeMissingUserStations,
  USER_STATION_LIMIT, TRANSFER_CANDIDATE_LIMIT, MAX_USER_PAIRS,
} from './userRoutePriority';
export type { UserStationPair } from './userRoutePriority';
export { LuLuTongUpdater } from './luLuTong';
export { SearchEngine } from './searchEngine';
export type { SearchMode, SearchExtras } from './searchEngine';
export {
  PRODUCT_MAX_TRANSFERS,
  PRODUCT_SEARCH_DEFAULTS,
  SearchRequestError,
  createSearchRequest,
  resolveSearchOptions,
  resolveStationId,
} from './searchRequest';
export type { SearchRequest, StationLookup } from './searchRequest';
