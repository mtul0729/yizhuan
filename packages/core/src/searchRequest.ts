import { SearchOptions } from './types';

/** 站名查询所需的最小数据接口。 */
export interface StationLookup {
  findStation(name: string): number;
}

/** 三端共用的产品级查询请求。字段描述用户意图，不暴露引擎内部命名。 */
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

export class SearchRequestError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'SearchRequestError';
  }
}

const DEFAULT_ALLOWED_TYPES = ['G', 'D', 'C', 'S', 'T', 'K', 'Z', 'N', 'V', 'Y'];

/** 产品硬上限：超过 3 次换乘的行程容错率过低，不作为可选方案。 */
export const PRODUCT_MAX_TRANSFERS = 3;

/** 产品默认值：核心 SearchOptions 的默认值只服务引擎自身，不直接作为用户默认。 */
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

/** 完整站名优先；找不到时再依次去掉“火车站 / 车站 / 站”后缀。 */
export function resolveStationId(lookup: StationLookup, name: string): number {
  const trimmed = (name || '').trim();
  if (!trimmed) return -1;
  let id = lookup.findStation(trimmed);
  if (id >= 0) return id;
  const suffixes = ['火车站', '车站', '站'];
  for (let i = 0; i < suffixes.length; i++) {
    const suffix = suffixes[i];
    if (trimmed.length <= suffix.length || !trimmed.endsWith(suffix)) continue;
    const base = trimmed.slice(0, trimmed.length - suffix.length).trim();
    if (!base) continue;
    id = lookup.findStation(base);
    if (id >= 0) return id;
  }
  return -1;
}

type RequestInput = Partial<SearchRequest>;

function numberField(
  input: RequestInput,
  name: keyof SearchRequest,
  fallback: number,
  min: number,
  max: number,
): number {
  const value = input[name];
  if (value === undefined) return fallback;
  if (typeof value !== 'number' || !Number.isInteger(value)) {
    throw new SearchRequestError(name + ' 需要整数');
  }
  if (value < min || value > max) {
    throw new SearchRequestError(name + ' 需要在 ' + min + '–' + max + ' 之间');
  }
  return value;
}

function booleanField(
  input: RequestInput,
  name: keyof SearchRequest,
  fallback: boolean,
): boolean {
  const value = input[name];
  if (value === undefined) return fallback;
  if (typeof value !== 'boolean') throw new SearchRequestError(name + ' 需要布尔值');
  return value;
}

function textListField(
  input: RequestInput,
  name: keyof SearchRequest,
  fallback: string[],
): string[] {
  const value = input[name];
  if (value === undefined) return fallback.slice();
  if (!Array.isArray(value)) throw new SearchRequestError(name + ' 需要字符串数组');
  const result: string[] = [];
  for (let i = 0; i < value.length; i++) {
    const item = value[i];
    if (typeof item !== 'string') {
      throw new SearchRequestError(name + ' 需要字符串数组');
    }
    const text = item.trim();
    if (text && result.indexOf(text) < 0) result.push(text);
  }
  return result;
}

function allowedTypesField(input: RequestInput): string[] {
  const raw = textListField(input, 'allowedTypes', PRODUCT_SEARCH_DEFAULTS.allowedTypes);
  const result: string[] = [];
  for (let i = 0; i < raw.length; i++) {
    const type = raw[i].toUpperCase();
    if (!/^[A-Z]$/.test(type)) {
      throw new SearchRequestError('allowedTypes 需要单个车型字母，收到 ' + raw[i]);
    }
    if (result.indexOf(type) < 0) result.push(type);
  }
  return result;
}

function stationIds(
  names: string[],
  lookup: StationLookup,
  missingLabel: string,
  requireAll: boolean,
): number[] {
  const ids: number[] = [];
  const missing: string[] = [];
  for (let i = 0; i < names.length; i++) {
    const id = resolveStationId(lookup, names[i]);
    if (id < 0) {
      missing.push(names[i]);
    } else if (ids.indexOf(id) < 0) {
      ids.push(id);
    }
  }
  if (requireAll && missing.length > 0) {
    throw new SearchRequestError('找不到' + missingLabel + '：' + missing.join('、'));
  }
  return ids;
}

/** 校验请求，并把产品字段映射为引擎参数。每次查询都返回新的 SearchOptions。 */
export function resolveSearchOptions(
  input: RequestInput,
  lookup: StationLookup,
): SearchOptions {
  if (!input || typeof input !== 'object' || Array.isArray(input)) {
    throw new SearchRequestError('搜索参数需要对象');
  }
  const defaults = PRODUCT_SEARCH_DEFAULTS;
  const request: SearchRequest = {
    maxTransfers: numberField(
      input, 'maxTransfers', defaults.maxTransfers, 0, PRODUCT_MAX_TRANSFERS,
    ),
    minTransferMinutes: numberField(
      input, 'minTransferMinutes', defaults.minTransferMinutes, 0, 240,
    ),
    resultLimit: numberField(input, 'resultLimit', defaults.resultLimit, 1, 200),
    allowedTypes: allowedTypesField(input),
    bannedTrainNumbers: textListField(
      input, 'bannedTrainNumbers', defaults.bannedTrainNumbers,
    ),
    earliestDeparture: numberField(
      input, 'earliestDeparture', defaults.earliestDeparture, 0, 1439,
    ),
    latestDeparture: numberField(
      input, 'latestDeparture', defaults.latestDeparture, 0, 1439,
    ),
    earliestArrival: numberField(
      input, 'earliestArrival', defaults.earliestArrival, 0, 1439,
    ),
    latestArrival: numberField(
      input, 'latestArrival', defaults.latestArrival, 0, 1439,
    ),
    arrivalMustBeSameDay: booleanField(
      input, 'arrivalMustBeSameDay', defaults.arrivalMustBeSameDay,
    ),
    arrivalMustBeNextDay: booleanField(
      input, 'arrivalMustBeNextDay', defaults.arrivalMustBeNextDay,
    ),
    anyDepartureTime: booleanField(
      input, 'anyDepartureTime', defaults.anyDepartureTime,
    ),
    includeSameCityAtOrigin: booleanField(
      input, 'includeSameCityAtOrigin', defaults.includeSameCityAtOrigin,
    ),
    includeSameCityAtDestination: booleanField(
      input, 'includeSameCityAtDestination',
      defaults.includeSameCityAtDestination,
    ),
    transferStations: textListField(
      input, 'transferStations', defaults.transferStations,
    ),
    mustPassStations: textListField(
      input, 'mustPassStations', defaults.mustPassStations,
    ),
    restrictTransfersToStations: booleanField(
      input, 'restrictTransfersToStations', defaults.restrictTransfersToStations,
    ),
    maxArrivalDays: numberField(
      input, 'maxArrivalDays', defaults.maxArrivalDays, 1, 14,
    ),
    excludeNoHardSeat: booleanField(
      input, 'excludeNoHardSeat', defaults.excludeNoHardSeat,
    ),
    excludeAllSoftSleeper: booleanField(
      input, 'excludeAllSoftSleeper', defaults.excludeAllSoftSleeper,
    ),
    allowSameCityTransfer: booleanField(
      input, 'allowSameCityTransfer', defaults.allowSameCityTransfer,
    ),
    startMinutes: numberField(input, 'startMinutes', defaults.startMinutes, -1, 10080),
    allowOvernightTransfer: booleanField(
      input, 'allowOvernightTransfer', defaults.allowOvernightTransfer,
    ),
  };
  if (request.arrivalMustBeSameDay && request.arrivalMustBeNextDay) {
    throw new SearchRequestError('到达日期不能同时勾选当天和次日');
  }

  const options = new SearchOptions();
  options.maxTransfers = request.maxTransfers;
  options.minTransferMinutes = request.minTransferMinutes;
  options.topK = request.resultLimit;
  options.allowedTypes = new Set<string>(request.allowedTypes);
  options.banned = request.bannedTrainNumbers.slice();
  options.anyTime = request.anyDepartureTime;
  options.departEarliest = request.anyDepartureTime ? 0 : request.earliestDeparture;
  options.departLatest = request.anyDepartureTime ? 1439 : request.latestDeparture;
  options.arriveEarliest = request.earliestArrival;
  options.arriveLatest = request.latestArrival;
  options.arriveSameDay = request.arrivalMustBeSameDay;
  options.arriveNextDay = request.arrivalMustBeNextDay;
  options.maxArrivalDays = request.maxArrivalDays;
  options.includeSameCityAtStart = request.includeSameCityAtOrigin;
  options.includeSameCityAtDestination = request.includeSameCityAtDestination;
  options.restrictTransfers = request.restrictTransfersToStations;
  options.transferStations = new Set<number>(stationIds(
    request.transferStations,
    lookup,
    '换乘站',
    request.restrictTransfersToStations,
  ));
  options.mustPassStations = stationIds(
    request.mustPassStations,
    lookup,
    '必经站',
    true,
  );
  options.transferNote = request.transferStations.join('、');
  options.bedRules = null;
  options.excludeNoHardSeat = request.excludeNoHardSeat;
  options.excludeAllSoftSleeper = request.excludeAllSoftSleeper;
  options.allowSameCityTransfer = request.allowSameCityTransfer;
  options.allowOvernightTransfer = request.allowOvernightTransfer;
  options.startMinutes = request.startMinutes;
  return options;
}
