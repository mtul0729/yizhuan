/** 产品级查询请求：字段描述用户意图，由 Rust 服务端校验并执行。 */

export interface SearchRequest {
  maxTransfers: number;
  minTransferMinutes: number;
  resultLimit: number;
  allowedTypes: string[];
  bannedTrainNumbers: string[];
  earliestDeparture: number;
  latestDeparture: number;
  earliestArrival: number;
  latestArrival: number;
  /** 到达上限只匹配出发当天；与 arrivalMustBeNextDay 互斥。 */
  arrivalMustBeSameDay: boolean;
  arrivalMustBeNextDay: boolean;
  anyDepartureTime: boolean;
  includeSameCityAtOrigin: boolean;
  /** 目的城市接受任一车站；不额外补入城接驳。 */
  includeSameCityAtDestination: boolean;
  transferStations: string[];
  mustPassStations: string[];
  restrictTransfersToStations: boolean;
  maxArrivalDays: number;
  excludeNoHardSeat: boolean;
  excludeAllSoftSleeper: boolean;
  allowSameCityTransfer: boolean;
  startMinutes: number;
  /** 多换乘允许隔夜衔接；默认关闭，避免慢查询。 */
  allowOvernightTransfer: boolean;
}

const DEFAULT_ALLOWED_TYPES = ['G', 'D', 'C', 'S', 'T', 'K', 'Z', 'N', 'V', 'Y'];

/** 产品硬上限：超过 3 次换乘的行程容错率过低，不作为可选方案。 */
export const PRODUCT_MAX_TRANSFERS = 3;

/** 产品默认值；引擎自身的默认值不直接暴露给用户。 */
export const PRODUCT_SEARCH_DEFAULTS: Readonly<SearchRequest> = Object.freeze({
  maxTransfers: PRODUCT_MAX_TRANSFERS,
  minTransferMinutes: 15,
  resultLimit: 50,
  allowedTypes: DEFAULT_ALLOWED_TYPES.slice(),
  bannedTrainNumbers: [],
  earliestDeparture: 0,
  latestDeparture: 1439,
  earliestArrival: 0,
  latestArrival: 1439,
  arrivalMustBeSameDay: false,
  arrivalMustBeNextDay: false,
  anyDepartureTime: false,
  includeSameCityAtOrigin: false,
  includeSameCityAtDestination: false,
  transferStations: [],
  mustPassStations: [],
  restrictTransfersToStations: false,
  maxArrivalDays: 4,
  excludeNoHardSeat: false,
  excludeAllSoftSleeper: false,
  allowSameCityTransfer: true,
  startMinutes: -1,
  allowOvernightTransfer: false,
});

export function createSearchRequest(
  overrides: Partial<SearchRequest> = {},
): SearchRequest {
  const defaults = PRODUCT_SEARCH_DEFAULTS;
  return {
    maxTransfers: overrides.maxTransfers ?? defaults.maxTransfers,
    minTransferMinutes: overrides.minTransferMinutes ?? defaults.minTransferMinutes,
    resultLimit: overrides.resultLimit ?? defaults.resultLimit,
    allowedTypes: (overrides.allowedTypes ?? defaults.allowedTypes).slice(),
    bannedTrainNumbers:
      (overrides.bannedTrainNumbers ?? defaults.bannedTrainNumbers).slice(),
    earliestDeparture: overrides.earliestDeparture ?? defaults.earliestDeparture,
    latestDeparture: overrides.latestDeparture ?? defaults.latestDeparture,
    earliestArrival: overrides.earliestArrival ?? defaults.earliestArrival,
    latestArrival: overrides.latestArrival ?? defaults.latestArrival,
    arrivalMustBeSameDay:
      overrides.arrivalMustBeSameDay ?? defaults.arrivalMustBeSameDay,
    arrivalMustBeNextDay:
      overrides.arrivalMustBeNextDay ?? defaults.arrivalMustBeNextDay,
    anyDepartureTime: overrides.anyDepartureTime ?? defaults.anyDepartureTime,
    includeSameCityAtOrigin:
      overrides.includeSameCityAtOrigin ?? defaults.includeSameCityAtOrigin,
    includeSameCityAtDestination:
      overrides.includeSameCityAtDestination ??
      defaults.includeSameCityAtDestination,
    transferStations: (overrides.transferStations ?? defaults.transferStations).slice(),
    mustPassStations: (overrides.mustPassStations ?? defaults.mustPassStations).slice(),
    restrictTransfersToStations:
      overrides.restrictTransfersToStations ?? defaults.restrictTransfersToStations,
    maxArrivalDays: overrides.maxArrivalDays ?? defaults.maxArrivalDays,
    excludeNoHardSeat: overrides.excludeNoHardSeat ?? defaults.excludeNoHardSeat,
    excludeAllSoftSleeper:
      overrides.excludeAllSoftSleeper ?? defaults.excludeAllSoftSleeper,
    allowSameCityTransfer:
      overrides.allowSameCityTransfer ?? defaults.allowSameCityTransfer,
    startMinutes: overrides.startMinutes ?? defaults.startMinutes,
    allowOvernightTransfer:
      overrides.allowOvernightTransfer ?? defaults.allowOvernightTransfer,
  };
}
