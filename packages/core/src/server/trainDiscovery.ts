/**
 * 按查询补全：用车站大屏找快照里完全没有的车次，再逐趟拉停站写覆盖。
 *
 * 只查用户问的两个站和当天，不发全量同步。车站大屏结果进 `upstream_cache`
 * 做短时缓存；每趟停站仍由 `syncTrainStops` 校验顺序、diff 与落库。
 */
import type { PlatformBridge } from '../bridge';
import { isIsoDate } from '../datedSnapshots';
import { ServiceCalendar } from '../serviceCalendar';
import { normalizeStationName } from '../stationCodes';
import type { DiscoveredTrain, Journey } from '../types';
import {
  classifyDiscoverySkipReason,
  DISCOVERY_AUDIT_SOURCE,
  type DiscoveryStatsSink,
} from './discoveryStatsStore';
import type { JsonCacheStore } from './upstreamCache';
import { parseStationDepartures, parseTrainTerminals } from './stationDepartureStore';
import type {
  DiscoverTransferResult,
  DiscoverWindowResult,
} from './searchPortTypes';
import type { SqliteSnapshotStore } from './snapshotStore';
import { syncTrainStops } from './trainSync';
export type {
  DiscoverTransferResult,
  DiscoverWindowResult,
} from './searchPortTypes';

export const DISCOVERY_CACHE_NAMESPACE = 'station-board';
export const DEFAULT_DISCOVERY_TTL_MS = 10 * 60 * 1000;
export const DEFAULT_DISCOVERY_BUDGET = 4;
export { DISCOVERY_AUDIT_SOURCE };
export {
  DEFAULT_TRANSFER_MAX_HUBS,
  DEFAULT_TRANSFER_MAX_JOURNEYS,
  discoveryNotice,
} from './searchNotice';

export interface DiscoverCandidate {
  code: string;
  trainNo: string;
  /** 车站大屏的始发 / 终到站名；旧缓存可能没有。 */
  from?: string;
  to?: string;
}

export interface TransferTarget {
  /** 换乘段车次的始发日。 */
  serviceDate: string;
  /** 换乘段的上车站。 */
  hub: string;
}

/**
 * 从搜索结果里提取换乘站，作为下一轮按站补全的目标。
 *
 * 每趟行程只取最后一段的出发站：这是真正决定“能不能到终点”的换乘点，
 * 多段行程的中间换乘不逐个试。按出现顺序取前 `limit` 个，同名只算一次。
 */
export function collectTransferTargets(
  journeys: readonly Journey[],
  stationName: (id: number) => string,
  limit = 2,
): TransferTarget[] {
  const seen = new Set<string>();
  const result: TransferTarget[] = [];
  for (let j = 0; j < journeys.length; j++) {
    const legs = journeys[j].legs;
    if (legs.length < 2) continue;
    const last = legs[legs.length - 1];
    const name = stationName(last.fromStation);
    if (!name || !isIsoDate(last.serviceDate)) continue;
    if (seen.has(name)) continue;
    seen.add(name);
    result.push({ serviceDate: last.serviceDate, hub: name });
    if (result.length >= limit) return result;
  }
  return result;
}

export interface DiscoverTransferOptions
  extends Omit<DiscoverWindowOptions, 'serviceDate' | 'from' | 'to' | 'budget'> {
  /** 最终目的地。 */
  to: string;
  journeys: readonly Journey[];
  stationName: (id: number) => string;
  maxHubs?: number;
  /** 每个换乘站最多补几趟。 */
  perHubBudget?: number;
  /** 不参与补全的站名，通常传查询起点。 */
  exclude?: readonly string[];
}

/**
 * 按搜索结果里的换乘站补全“换乘站→终点”的缺失车次。
 *
 * 仍按换乘站与终点的两站交集判断，避免把“终到不在终点”的直达车漏掉；
 * 每个换乘站单独受预算限制。
 */
export async function discoverTransferSegments(
  options: DiscoverTransferOptions,
): Promise<DiscoverTransferResult> {
  const targets = collectTransferTargets(
    options.journeys,
    options.stationName,
    options.maxHubs ?? 2,
  );
  const exclude = new Set(options.exclude || []);
  const budget = Math.max(0, Math.floor(options.perHubBudget ?? 2));
  const results: DiscoverWindowResult[] = [];
  if (budget === 0) return { changed: false, remaining: 0, results };
  for (let i = 0; i < targets.length; i++) {
    const target = targets[i];
    if (!target.hub || target.hub === options.to || exclude.has(target.hub)) continue;
    results.push(await discoverWindowTrains({
      bridge: options.bridge,
      store: options.store,
      runtimeDir: options.runtimeDir,
      cache: options.cache,
      ttlMs: options.ttlMs,
      now: options.now,
      log: options.log,
      discover: options.discover,
      fetchStops: options.fetchStops,
      stats: options.stats,
      source: options.source,
      serviceDate: target.serviceDate,
      from: target.hub,
      to: options.to,
      budget,
    }));
  }
  const changed = results.some((result) => result.created + result.updated > 0);
  const remaining = results.reduce((sum, result) => sum + result.remaining, 0);
  return { changed, remaining, results };
}

const STATION_SUFFIXES = ['火车站', '车站', '站'];

/** 与索引、单趟同步共用站名口径，避免“甲”和“甲站”被当成两个站。 */
function stationKey(raw: string): string {
  let name = normalizeStationName(raw);
  for (let i = 0; i < STATION_SUFFIXES.length; i++) {
    const suffix = STATION_SUFFIXES[i];
    if (name.length > suffix.length && name.endsWith(suffix)) {
      name = name.slice(0, name.length - suffix.length);
      break;
    }
  }
  return name;
}

type DiscoverFn = (
  date: Date,
  stationNames: string[],
  bridge: PlatformBridge,
  runtimeDir: string,
  log?: (line: string) => void,
  options?: { cache?: boolean },
) => Promise<{
  trains: DiscoveredTrain[];
  queried: number;
  byStationName?: Map<string, Set<string>>;
}>;

export interface DiscoverWindowOptions {
  serviceDate: string;
  from: string;
  to: string;
  bridge: PlatformBridge;
  store: SqliteSnapshotStore;
  /** 路路通缓存目录下的 runtime，用于站名电报码。 */
  runtimeDir: string;
  cache?: JsonCacheStore | null;
  budget?: number;
  ttlMs?: number;
  now?: () => number;
  log?: (line: string) => void;
  /** 可选的观测落点；写失败不影响补全。 */
  stats?: DiscoveryStatsSink;
  /** 覆盖来源；默认 12306 车站大屏。 */
  source?: string;
  /** 测试注入；默认调用 12306 车站大屏。 */
  discover?: DiscoverFn;
  fetchStops?: (
    trainNo: string,
    date: Date,
    bridge: PlatformBridge,
  ) => Promise<string[]>;
}

function emptyResult(options: DiscoverWindowOptions, reason: string): DiscoverWindowResult {
  return {
    serviceDate: options.serviceDate,
    from: options.from,
    to: options.to,
    reason,
    cached: false,
    queried: 0,
    candidates: 0,
    missing: 0,
    remaining: 0,
    attempted: 0,
    created: 0,
    updated: 0,
    unchanged: 0,
    failed: 0,
    budgetSkipped: 0,
    requestFailed: false,
    skipped: [],
  };
}

function finish(
  options: DiscoverWindowOptions,
  result: DiscoverWindowResult,
): DiscoverWindowResult {
  if (!options.stats) return result;
  try {
    let skipNoTrainNo = 0;
    let skipNotInSequence = 0;
    let skipSparseStops = 0;
    let skipOther = 0;
    for (let i = 0; i < result.skipped.length; i++) {
      const reason = classifyDiscoverySkipReason(result.skipped[i].reason);
      if (reason === 'noTrainNo') skipNoTrainNo++;
      else if (reason === 'notInSequence') skipNotInSequence++;
      else if (reason === 'sparseStops') skipSparseStops++;
      else skipOther++;
    }
    options.stats.record({
      serviceDate: result.serviceDate,
      fromStation: result.from,
      toStation: result.to,
      source: options.source || DISCOVERY_AUDIT_SOURCE,
      cached: result.cached,
      queried: result.queried,
      candidates: result.candidates,
      missing: result.missing,
      attempted: result.attempted,
      created: result.created,
      updated: result.updated,
      unchanged: result.unchanged,
      skipped: result.skipped.length,
      skipNoTrainNo,
      skipNotInSequence,
      skipSparseStops,
      skipOther,
      failed: result.failed,
      requestFailed: result.requestFailed,
      budgetSkipped: result.budgetSkipped,
      remaining: result.remaining,
      at: new Date(options.now ? options.now() : Date.now()).toISOString(),
    });
  } catch (error) {
    options.log?.('发现统计写入失败（不影响补全）：' +
      (error instanceof Error ? error.message : String(error)));
  }
  return result;
}

function readCached(value: unknown): DiscoverCandidate[] | null {
  if (!Array.isArray(value)) return null;
  const result: DiscoverCandidate[] = [];
  for (let i = 0; i < value.length; i++) {
    const entry = value[i] as { code?: unknown; trainNo?: unknown; from?: unknown; to?: unknown };
    const code = String(entry?.code || '').trim();
    if (!code) continue;
    result.push({
      code,
      trainNo: String(entry?.trainNo || ''),
      from: String(entry?.from || ''),
      to: String(entry?.to || ''),
    });
  }
  return result;
}

function localDate(serviceDate: string): Date {
  const parts = serviceDate.split('-').map(Number);
  return new Date(parts[0], parts[1] - 1, parts[2]);
}

export async function discoverWindowTrains(
  options: DiscoverWindowOptions,
): Promise<DiscoverWindowResult> {
  const { serviceDate, from, to } = options;
  if (!isIsoDate(serviceDate)) throw new Error('服务日不合法：' + serviceDate);
  if (!from || !to || from === to) return emptyResult(options, '查询站对不合法');
  if (!options.store.has(serviceDate)) return emptyResult(options, '该服务日没有快照');
  const snapshot = options.store.read(serviceDate);
  if (!snapshot) return emptyResult(options, '该服务日没有快照');

  const localStops = new Map<string, Map<string, number>>();
  const rows = parseStationDepartures(serviceDate, snapshot.text);
  for (let i = 0; i < rows.length; i++) {
    const row = rows[i];
    let stops = localStops.get(row.trainCode);
    if (!stops) {
      stops = new Map<string, number>();
      localStops.set(row.trainCode, stops);
    }
    const name = stationKey(row.stationName);
    const seen = stops.get(name);
    if (seen === undefined || row.stopSeq < seen) stops.set(name, row.stopSeq);
  }
  const fromKey = stationKey(from);
  const toKey = stationKey(to);
  const terminals = parseTrainTerminals(snapshot.text);
  /**
   * 本地已有该车次、且确实经过查询区间，才不用重新校正。
   * 按站索引不含终点站；终点缺失时只有确认它就是该车终到站才算覆盖。
   */
  const locallyComplete = (code: string): boolean => {
    const stops = localStops.get(code);
    if (!stops) return false;
    const fromSeq = stops.get(fromKey);
    if (fromSeq === undefined) return false;
    const toSeq = stops.get(toKey);
    if (toSeq !== undefined) return fromSeq < toSeq;
    return stationKey(terminals.get(code) || '') === toKey;
  };

  const log = options.log || (() => undefined);
  const ttlMs = options.ttlMs ?? DEFAULT_DISCOVERY_TTL_MS;
  // v5 起同时过滤“终到查询起点”的反方向车，旧键直接失效。
  const cacheKey = serviceDate + '|' + from + '|' + to + '|v5';
  const isReverseCandidate = (candidate: DiscoverCandidate): boolean =>
    stationKey(candidate.from || '') === toKey ||
    stationKey(candidate.to || '') === fromKey;
  let cached = false;
  let queried = 0;
  let fallbackTried = false;
  let candidates: DiscoverCandidate[] = [];
  const hit = options.cache
    ? readCached(options.cache.get(DISCOVERY_CACHE_NAMESPACE, cacheKey))
    : null;
  if (hit) {
    cached = true;
    candidates = hit.filter((entry) => !isReverseCandidate(entry));
  } else {
    const discover = options.discover || ServiceCalendar.discoverByStations;
    let found;
    try {
      found = await discover(
        localDate(serviceDate),
        [from, to],
        options.bridge,
        options.runtimeDir,
        log,
        { cache: false },
      );
    } catch (error) {
      const result = emptyResult(
        options,
        '车站大屏请求失败：' + (error instanceof Error ? error.message : String(error)),
      );
      result.requestFailed = true;
      return finish(options, result);
    }
    queried = found.queried;
    const fromCodes = found.byStationName?.get(from) || new Set<string>();
    const trainByCode = new Map<string, DiscoveredTrain>();
    for (let i = 0; i < found.trains.length; i++) {
      trainByCode.set(found.trains[i].code, found.trains[i]);
    }
    const byCode = (a: DiscoverCandidate, b: DiscoverCandidate): number =>
      a.code < b.code ? -1 : a.code > b.code ? 1 : 0;
    /** 只认终到站等于查询终点的车次：值得花预算拉停站，不试无关方向。 */
    const rankByTerminal = (codes: Set<string>): DiscoverCandidate[] => {
      const ranked: Array<{ candidate: DiscoverCandidate; rank: number }> = [];
      codes.forEach((code) => {
        const train = trainByCode.get(code);
        if (!train) return;
        if (stationKey(train.to) !== toKey) return;
        ranked.push({
          candidate: { code, trainNo: train.trainNo, from: train.from, to: train.to },
          rank: stationKey(train.from) === fromKey ? 0 : 1,
        });
      });
      ranked.sort((a, b) => a.rank - b.rank || byCode(a.candidate, b.candidate));
      return ranked.map((entry) => entry.candidate);
    };

    const toCodes = found.byStationName?.get(to) || new Set<string>();
    const intersection: DiscoverCandidate[] = [];
    fromCodes.forEach((code) => {
      if (!toCodes.has(code)) return;
      const train = trainByCode.get(code);
      // 大屏同时包含到达车：始发站是查询终点、或终到站是查询起点的车
      // 都是反方向，别浪费停站预算。
      const candidate: DiscoverCandidate = {
        code,
        trainNo: train?.trainNo || '',
        from: train?.from || '',
        to: train?.to || '',
      };
      if (isReverseCandidate(candidate)) return;
      intersection.push(candidate);
    });
    // 终到站就是查询终点的车更像直达车，优先用预算。
    intersection.sort((a, b) =>
      (stationKey(a.to || '') === toKey ? 0 : 1) -
      (stationKey(b.to || '') === toKey ? 0 : 1) || byCode(a, b));
    candidates = intersection;
    if (!intersection.some((entry) => !locallyComplete(entry.code))) {
      // 交集为空、或交集车次本地都已覆盖，不代表没有直达车：车站大屏
      // 可能在某一端漏了车次。用出发站大屏兜底，只认终到站匹配的车次。
      fallbackTried = true;
      candidates = rankByTerminal(fromCodes);
    }
    if (options.cache) options.cache.set(DISCOVERY_CACHE_NAMESPACE, cacheKey, candidates, ttlMs);
  }

  const missing = candidates.filter((entry) => !locallyComplete(entry.code));
  const budget = Math.max(0, Math.floor(options.budget ?? DEFAULT_DISCOVERY_BUDGET));
  const selected = missing.slice(0, budget);
  const result: DiscoverWindowResult = {
    serviceDate,
    from,
    to,
    reason: '',
    cached,
    queried,
    candidates: candidates.length,
    missing: missing.length,
    remaining: Math.max(0, missing.length - selected.length),
    attempted: selected.length,
    created: 0,
    updated: 0,
    unchanged: 0,
    failed: 0,
    budgetSkipped: Math.max(0, missing.length - selected.length),
    requestFailed: false,
    skipped: [],
  };
  if (selected.length === 0) {
    if (missing.length > 0) {
      result.reason = '超出本次补全预算';
    } else if (queried === 0 && candidates.length === 0) {
      result.reason = '缺少站名电报码；先运行 snapshots sync 或更新离线包';
    } else if (fallbackTried) {
      result.reason = '站对交集为空；出发站大屏也没有未入库的终到匹配车次';
    } else {
      result.reason = '没有发现缺失车次';
    }
    return finish(options, result);
  }

  for (let i = 0; i < selected.length; i++) {
    const entry = selected[i];
    if (!entry.trainNo) {
      result.skipped.push({ trainCode: entry.code, reason: '车站大屏没有返回 train_no' });
      continue;
    }
    const synced = await syncTrainStops({
      serviceDate,
      trainCode: entry.code,
      trainNo: entry.trainNo,
      bridge: options.bridge,
      store: options.store,
      source: options.source || DISCOVERY_AUDIT_SOURCE,
      requireSequence: { from, to },
      deferIndex: true,
      log,
      fetchStops: options.fetchStops,
    });
    if (synced.action === 'created') result.created++;
    else if (synced.action === 'updated') result.updated++;
    else if (synced.action === 'unchanged') result.unchanged++;
    else if (synced.action === 'failed') result.failed++;
    else result.skipped.push({ trainCode: entry.code, reason: synced.reason });
  }
  if (result.created + result.updated > 0) options.store.rebuildStationIndex(serviceDate);
  return finish(options, result);
}
