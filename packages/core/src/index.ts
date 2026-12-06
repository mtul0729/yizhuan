/** 公共 API 门面：三端只依赖本文件。 */
export type { PlatformBridge } from './bridge';

/** 有构造函数的 class 必须值导出：三端会在运行时 new 这些构造器。 */
export {
  Station, Train, SearchOptions, Journey, MultiOptions, SplitOptions,
  isLeg, isCityLeg, DESKTOP_PROFILE, MOBILE_PROFILE, RunStatus,
} from './types';
/** 纯接口 / 类型别名保持 type 导出，不产生运行时代码。 */
export type {
  Capabilities, CityLink, Leg, CityLeg, SequenceItem, BanRule, PerfProfile,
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

export {
  DATA_MANIFEST_SCHEMA_VERSION,
  parseDataManifest,
  loadDataManifest,
  checkManifestVersion,
  readTimetableHeader,
  BUNDLED_DATA_FILES,
  DATA_FILES,
  DATA_MANIFEST_FILE,
  MANIFEST_DATA_FILES,
  OPTIONAL_DATA_FILES,
  PUBLIC_DATA_FILES,
  SEED_SYNC_DATA_FILES,
  SOURCE_REQUIRED_DATA_FILES,
  UPDATE_REQUIRED_DATA_FILES,
  USER_EDITABLE_DATA_FILES,
  dataFileSpec,
  isPublicDataFile,
  isSourceRequiredDataFile,
} from './dataManifest';
export type {
  DataFileRole,
  DataFileSource,
  DataFileDistribution,
  DataFileSpec,
  DataManifest,
  DataManifestFile,
  ManifestValidation,
} from './dataManifest';
export type {
  JourneyArriveLine,
  JourneyCityLine,
  JourneyLegLine,
  JourneyTightTransfer,
  JourneyView,
  JourneyViewHeader,
  JourneyViewLine,
  JourneyWaitLine,
} from './journeyView';
export {
  REGION_PRIORITY_PREFIXES, BIG_SCREEN_STATION_LIMIT,
  isRegionPriorityStation, orderStationsByRegion,
} from './regionPriority';
export {
  buildUserPairs, collectUserStations, orderStationsByUserFirst, mergeMissingUserStations,
  USER_STATION_LIMIT, TRANSFER_CANDIDATE_LIMIT, MAX_USER_PAIRS,
} from './userRoutePriority';
export type { UserStationPair } from './userRoutePriority';
export {
  PRODUCT_MAX_TRANSFERS,
  PRODUCT_SEARCH_DEFAULTS,
  SearchRequestError,
  createSearchRequest,
  resolveSearchOptions,
  resolveStationId,
} from './searchRequest';
export type { SearchRequest, StationLookup } from './searchRequest';
