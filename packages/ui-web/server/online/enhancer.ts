import { addDaysIso } from '@train-transfer/core';
import {
  ONLINE_CACHE_TTL_MS,
  ONLINE_MIN_INTERVAL_MS,
  ONLINE_PERSIST_TTL_MS,
  ONLINE_PRICE_TTL_MS,
  ONLINE_TIMEOUT_MS,
} from './endpoints';
import { sleep } from './http';
import { createLeftTicketClient } from './leftTicket';
import {
  attachPrices,
  queryTicketPrice,
  type TicketPrice,
  type TicketPriceInput,
} from './price';
import { attachDiscounts } from './seatCodes';
import { normalizeStationName, splitStopCandidates } from './seatChange';
import { createStationCodeResolver } from './stationCodes';
import { queryPunctuality } from './punctuality';
import {
  OnlineUpstreamError,
  type OnlineAvailability,
  type OnlineEnhancementResult,
  type OnlineEnhancerDeps,
  type OnlineQuery,
  type OnlineSeatStop,
  type SeatChangeOption,
  type SeatChangeResult,
  type SeatChangeSegment,
  type TicketSeat,
} from './types';
import { onlineQueryKey } from './types';

export interface OnlineEnhancer {
  query(input: OnlineQuery): Promise<OnlineEnhancementResult>;
  seatChange(input: OnlineQuery): Promise<SeatChangeResult>;
}

function safeMessage(error: unknown): string {
  if (error instanceof OnlineUpstreamError) return error.message;
  if (error instanceof Error) {
    if (error.name === 'TimeoutError' || error.name === 'AbortError') {
      return '12306 请求超时';
    }
    return error.message;
  }
  return String(error);
}

function isoNow(now: number): string {
  return new Date(now).toISOString();
}

/** 车内换座最多试 3 个切分站、返回 2 个方案，并设总时长上限。 */
const SEAT_CHANGE_MAX_CANDIDATES = 3;
const SEAT_CHANGE_MAX_OPTIONS = 2;
const SEAT_CHANGE_BUDGET_MS = 25_000;

function seatAvailable(item: TicketSeat): boolean {
  const count = (item.count || '').trim();
  if (!count || count === '无' || count === '--') return false;
  if (/^\d+$/.test(count)) return Number(count) > 0;
  return count === '有' || count === '充足';
}

function hasAvailableSeat(items: readonly TicketSeat[]): boolean {
  return items.some(seatAvailable);
}

function lowestSeatPrice(items: readonly TicketSeat[]): number | undefined {
  const prices = items
    .filter(seatAvailable)
    .map((item) => item.price)
    .filter((price): price is number => price !== undefined);
  return prices.length > 0 ? Math.min(...prices) : undefined;
}

export function createOnlineEnhancer(options: OnlineEnhancerDeps = {}): OnlineEnhancer {
  const fetchImpl = options.fetchImpl ?? fetch;
  const timeoutMs = options.timeoutMs ?? ONLINE_TIMEOUT_MS;
  const cacheTtlMs = options.cacheTtlMs ?? ONLINE_CACHE_TTL_MS;
  const persistTtlMs = options.persistTtlMs ?? ONLINE_PERSIST_TTL_MS;
  const priceTtlMs = options.priceTtlMs ?? ONLINE_PRICE_TTL_MS;
  const minIntervalMs = options.minIntervalMs ?? ONLINE_MIN_INTERVAL_MS;
  const now = options.now ?? Date.now;
  const cacheStore = options.cacheStore;
  const deps = { fetchImpl, timeoutMs, now };
  const stations = createStationCodeResolver(deps);
  const tickets = createLeftTicketClient(deps);
  const cache = new Map<string, { expiresAt: number; value: OnlineEnhancementResult }>();
  const seatCache = new Map<string, { expiresAt: number; value: SeatChangeResult }>();
  const inflight = new Map<string, Promise<OnlineEnhancementResult>>();
  const seatInflight = new Map<string, Promise<SeatChangeResult>>();
  let queue: Promise<unknown> = Promise.resolve();
  let lastStart = 0;

  function cacheGet(namespace: string, key: string): unknown | null {
    try {
      return cacheStore?.get(namespace, key) ?? null;
    } catch {
      return null;
    }
  }

  function cacheSet(namespace: string, key: string, value: unknown, ttlMs: number): void {
    try {
      cacheStore?.set(namespace, key, value, ttlMs);
    } catch {
      // 缓存失败只影响复用，不影响本次在线结果。
    }
  }

  function priceCacheKey(input: TicketPriceInput): string {
    return [
      input.trainNo,
      input.date,
      input.fromStationNo,
      input.toStationNo,
      input.seatTypes,
    ].join('\t');
  }

  async function pricesFor(input: TicketPriceInput): Promise<TicketPrice[]> {
    const key = priceCacheKey(input);
    const cached = cacheGet('online-price', key);
    if (Array.isArray(cached)) return cached as TicketPrice[];
    const prices = await queryTicketPrice(deps, input);
    cacheSet('online-price', key, prices, priceTtlMs);
    return prices;
  }

  function storedResult(value: unknown): OnlineEnhancementResult | null {
    if (!value || typeof value !== 'object' || Array.isArray(value)) return null;
    const result = value as Partial<OnlineEnhancementResult>;
    if (
      typeof result.train !== 'string' ||
      typeof result.date !== 'string' ||
      typeof result.fetchedAt !== 'string' ||
      !result.availability ||
      !result.punctuality ||
      !Array.isArray(result.warnings)
    ) return null;
    return result as OnlineEnhancementResult;
  }

  function storedSeatChange(value: unknown): SeatChangeResult | null {
    if (!value || typeof value !== 'object' || Array.isArray(value)) return null;
    const result = value as Partial<SeatChangeResult>;
    if (
      typeof result.train !== 'string' ||
      typeof result.date !== 'string' ||
      typeof result.from !== 'string' ||
      typeof result.to !== 'string' ||
      typeof result.fetchedAt !== 'string' ||
      (result.status !== 'ok' && result.status !== 'unavailable') ||
      !Array.isArray(result.options) ||
      !Array.isArray(result.warnings)
    ) return null;
    return result as SeatChangeResult;
  }

  /** 串行化上游请求并保持最小间隔；只影响在线增强，不影响离线搜索。 */
  function throttle<T>(task: () => Promise<T>): Promise<T> {
    const run = queue.then(async () => {
      const wait = Math.max(0, lastStart + minIntervalMs - now());
      if (wait > 0) await sleep(wait);
      lastStart = now();
      return task();
    });
    queue = run.catch(() => undefined);
    return run;
  }

  interface TicketLookupResult {
    availability: OnlineAvailability;
    warnings: string[];
  }

  /** 单段余票 + 票价；车内换座复用同一套解析与降级逻辑。 */
  async function lookupAvailability(input: OnlineQuery): Promise<TicketLookupResult> {
    const warnings: string[] = [];
    let fromCode = '';
    let toCode = '';
    try {
      fromCode = await stations.codeFor(input.from);
      toCode = await stations.codeFor(input.to);
      const lookup = await tickets.lookup({
        train: input.train,
        date: input.date,
        fromCode,
        toCode,
      });
      if (!lookup) {
        return {
          availability: {
            status: 'unavailable',
            reason: 'notFound',
            from: input.from,
            to: input.to,
            items: [],
            message: '该日期未查到本次列车余票信息',
          },
          warnings,
        };
      }
      warnings.push(...lookup.warnings);
      let items = lookup.items;
      try {
        const prices = await pricesFor({
          trainNo: lookup.trainNo,
          date: input.date,
          fromStationNo: lookup.fromStationNo,
          toStationNo: lookup.toStationNo,
          seatTypes: lookup.seatTypes,
          cookie: tickets.cookie(),
        });
        items = attachPrices(items, prices);
      } catch (error) {
        warnings.push('票价未查询：' + safeMessage(error));
      }
      items = attachDiscounts(items, lookup.discounts);
      return {
        availability: {
          status: 'ok',
          from: input.from,
          to: input.to,
          exchange: lookup.exchange,
          items,
          message: items.length === 0 ? '暂无可售席别' : undefined,
        },
        warnings,
      };
    } catch (error) {
      return {
        availability: {
          status: 'unavailable',
          reason: 'error',
          from: input.from,
          to: input.to,
          items: [],
          message: safeMessage(error),
        },
        warnings,
      };
    }
  }

  async function runQuery(input: OnlineQuery): Promise<OnlineEnhancementResult> {
    const { availability, warnings } = await lookupAvailability(input);

    let punctuality;
    try {
      punctuality = await queryPunctuality(
        { fetchImpl, timeoutMs },
        { train: input.train, station: input.from, direction: 'depart' },
      );
    } catch (error) {
      punctuality = { status: 'unavailable' as const, message: safeMessage(error) };
    }

    return {
      train: input.train,
      date: input.date,
      fetchedAt: isoNow(now()),
      availability,
      punctuality,
      warnings,
    };
  }

  async function runSeatChange(input: OnlineQuery): Promise<SeatChangeResult> {
    const base = {
      train: input.train,
      date: input.date,
      from: input.from,
      to: input.to,
      fetchedAt: isoNow(now()),
    };
    const warnings: string[] = [];
    if (!options.stopsFor) {
      return {
        ...base,
        status: 'unavailable',
        message: '服务端未启用时刻表，无法计算车内换座',
        options: [],
        warnings,
      };
    }
    let stops: OnlineSeatStop[] | null;
    try {
      stops = await options.stopsFor(input);
    } catch (error) {
      return {
        ...base,
        status: 'unavailable',
        message: '读取停站失败：' + safeMessage(error),
        options: [],
        warnings,
      };
    }
    if (!stops || stops.length < 2) {
      return {
        ...base,
        status: 'unavailable',
        message: '时刻表里没有这趟车的停站数据',
        options: [],
        warnings,
      };
    }
    const candidates = splitStopCandidates(
      stops,
      input.from,
      input.to,
      SEAT_CHANGE_MAX_CANDIDATES,
    );
    if (candidates.length === 0) {
      return {
        ...base,
        status: 'unavailable',
        message: '这趟车在出发与到达之间没有可切分的中途停站',
        options: [],
        warnings,
      };
    }

    const started = now();
    const fromStop = stops.find(
      (stop) => normalizeStationName(stop.station) === normalizeStationName(input.from),
    );
    const fromDayOffset = fromStop?.dayOffset ?? 0;
    const found: SeatChangeOption[] = [];
    let queries = 0;
    let unavailable = 0;
    let lastSegmentAt = 0;
    const pacedLookup = async (query: OnlineQuery) => {
      const wait = Math.max(0, lastSegmentAt + minIntervalMs - now());
      if (wait > 0) await sleep(wait);
      lastSegmentAt = now();
      return lookupAvailability(query);
    };
    for (const change of candidates) {
      const changeStation = change.station;
      const secondDate = addDaysIso(input.date, change.dayOffset - fromDayOffset);
      if (now() - started > SEAT_CHANGE_BUDGET_MS) {
        warnings.push('查询达到时间上限，已提前结束');
        break;
      }
      const first = await pacedLookup({
        train: input.train,
        date: input.date,
        from: input.from,
        to: changeStation,
      });
      queries++;
      if (first.availability.status !== 'ok') unavailable++;
      if (first.availability.status !== 'ok' || !hasAvailableSeat(first.availability.items)) {
        continue;
      }
      const second = await pacedLookup({
        train: input.train,
        date: secondDate,
        from: changeStation,
        to: input.to,
      });
      queries++;
      if (second.availability.status !== 'ok') unavailable++;
      if (second.availability.status !== 'ok' || !hasAvailableSeat(second.availability.items)) {
        continue;
      }
      const segments: SeatChangeSegment[] = [
        {
          train: input.train,
          date: input.date,
          from: input.from,
          to: changeStation,
          availability: first.availability,
        },
        {
          train: input.train,
          date: secondDate,
          from: changeStation,
          to: input.to,
          availability: second.availability,
        },
      ];
      const prices = segments.map((segment) => lowestSeatPrice(segment.availability.items));
      const totalPrice = prices.every((price): price is number => price !== undefined)
        ? Math.round(prices.reduce((sum, price) => sum + price, 0) * 10) / 10
        : undefined;
      found.push({
        changeStation,
        segments,
        totalPrice,
        warnings: [...first.warnings, ...second.warnings],
      });
      if (found.length >= SEAT_CHANGE_MAX_OPTIONS) break;
    }
    if (found.length === 0) {
      if (queries > 0 && unavailable === queries) {
        return {
          ...base,
          status: 'unavailable',
          message: '12306 查询失败，未能核验分段余票',
          options: [],
          warnings,
        };
      }
      return {
        ...base,
        status: 'ok',
        message: '没有找到两段同时有票的切分方案',
        options: [],
        warnings,
      };
    }
    return { ...base, status: 'ok', options: found, warnings };
  }

  return {
    async query(input: OnlineQuery): Promise<OnlineEnhancementResult> {
      const key = onlineQueryKey(input);
      const cached = cache.get(key);
      if (cached && cached.expiresAt > now()) return cached.value;
      const running = inflight.get(key);
      if (running) return running;
      const persisted = storedResult(cacheGet('online-result', key));
      if (persisted) {
        cache.set(key, { expiresAt: now() + cacheTtlMs, value: persisted });
        return persisted;
      }

      const task = throttle(() => runQuery(input))
        .then((value) => {
          if (cache.size >= 200) {
            for (const [oldKey, entry] of cache) {
              if (entry.expiresAt <= now()) cache.delete(oldKey);
            }
            if (cache.size >= 200) cache.clear();
          }
          cache.set(key, { expiresAt: now() + cacheTtlMs, value });
          if (value.availability.status === 'ok') {
            cacheSet('online-result', key, value, persistTtlMs);
          }
          return value;
        })
        .finally(() => inflight.delete(key));
      inflight.set(key, task);
      return task;
    },
    async seatChange(input: OnlineQuery): Promise<SeatChangeResult> {
      const key = onlineQueryKey(input);
      const cached = seatCache.get(key);
      if (cached && cached.expiresAt > now()) return cached.value;
      const running = seatInflight.get(key);
      if (running) return running;
      const persisted = storedSeatChange(cacheGet('online-seat-change', key));
      if (persisted) {
        seatCache.set(key, { expiresAt: now() + cacheTtlMs, value: persisted });
        return persisted;
      }

      const task = throttle(() => runSeatChange(input))
        .then((value) => {
          if (seatCache.size >= 100) {
            for (const [oldKey, entry] of seatCache) {
              if (entry.expiresAt <= now()) seatCache.delete(oldKey);
            }
            if (seatCache.size >= 100) seatCache.clear();
          }
          seatCache.set(key, { expiresAt: now() + cacheTtlMs, value });
          if (value.status === 'ok') {
            cacheSet('online-seat-change', key, value, persistTtlMs);
          }
          return value;
        })
        .finally(() => seatInflight.delete(key));
      seatInflight.set(key, task);
      return task;
    },
  };
}
