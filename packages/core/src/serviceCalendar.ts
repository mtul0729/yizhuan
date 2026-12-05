import { httpGet, httpPost, type PlatformBridge } from './bridge';
import { dateKey, isoDate, joinPath, parseHm, splitLines } from './text';
import { normalizeStationName, parseStationNameIndex } from './stationCodes';
import {
  DEFAULT_SERVICE_STATUS_TTL_MS,
  isFreshServiceStatus,
  type ServiceStatusRecord,
  type ServiceStatusStore,
} from './serviceStatus';
import type { DiscoveredTrain, RunStatus as RunStatusType } from './types';
import { RunStatus } from './types';

const DIAGRAM_URL = 'https://mobile.12306.cn/wxxcx/wechat/bigScreen/queryTrainDiagram';
const SEARCH_URL = 'https://search.12306.cn/search/v1/train/search';
const DETAIL_URL = 'https://kyfw.12306.cn/otn/czxx/queryByTrainNo';
const STATION_URL = 'https://mobile.12306.cn/wxxcx/wechat/bigScreen/queryTrainByStation';
/** 开行状态是逐车请求：超时短、并发高，避免十几趟车串成几十秒。 */
const STATUS_TIMEOUT_MS = 3000;
const STATUS_CONCURRENCY = 12;

export interface ServiceCalendarCheckOptions {
  /** 持久化仓库；浏览器不传时只用进程内 TTL 缓存。 */
  store?: ServiceStatusStore;
  /** 调用方已知的快照版本；批量核验时传一次，避免逐条查询。 */
  revision?: number;
  /** 本次真正发起 12306 核验（而非命中缓存）时回调。 */
  onNetworkCheck?: () => void;
  now?: () => number;
  ttlMs?: number;
  /** 忽略进程内与持久化缓存，强制重新核验。 */
  force?: boolean;
  /** 单次开行状态请求超时；默认 3 秒。 */
  timeoutMs?: number;
  /** 批量核验并发；默认 12。 */
  concurrency?: number;
}

interface MemoryStatus {
  status: RunStatus;
  checkedAt: number;
  attempts?: number;
  lastAttemptAt?: number;
}

/** 12306 开行日历核验与临客发现。所有网络访问经 bridge.http。 */
export class ServiceCalendar {
  private static statusCache: Map<string, MemoryStatus> = new Map<string, MemoryStatus>();

  /** 双编号 / 日期变体归一为 12306 基本车次号。 */
  static baseCode(raw: string): string {
    if (!raw) return '';
    let s = raw.trim().toUpperCase();
    const slash = s.indexOf('/');
    if (slash >= 0) s = s.slice(0, slash);
    const bracket = s.indexOf('[');
    if (bracket >= 0) s = s.slice(0, bracket);
    if (s.length > 1 && s.charAt(s.length - 1) >= 'B' && s.charAt(s.length - 1) <= 'Z') {
      s = s.slice(0, -1);
    }
    if (s.length > 0 && /\d/.test(s.charAt(0))) s = 'N' + s;
    return s.trim();
  }

  /** 车次实例键；同一显示车次在不同服务日是不同实例。 */
  static scheduleKey(raw: string, serviceDate: string): string {
    const code = ServiceCalendar.baseCode(raw);
    if (!code) return '';
    return serviceDate ? serviceDate + ':' + code : code;
  }

  static clearCache(): void {
    ServiceCalendar.statusCache.clear();
  }

  private static cacheKey(
    code: string,
    serviceDate: string,
    revision?: number,
  ): string {
    const scope = revision === undefined ? 'local' : 'rev' + revision;
    return serviceDate + '|' + scope + '|' + ServiceCalendar.baseCode(code);
  }

  /** 网络异常或 12306 未收录返回 Unknown（离线规则保留）。 */
  static async check(
    code: string,
    date: Date,
    bridge: PlatformBridge,
    options: ServiceCalendarCheckOptions = {},
  ): Promise<RunStatus> {
    const base = ServiceCalendar.baseCode(code);
    if (!base) return RunStatus.Unknown;
    const serviceDate = isoDate(date);
    let revision = options.revision;
    if (revision === undefined && options.store?.revisionOf) {
      try {
        revision = await options.store.revisionOf(serviceDate);
      } catch (_error) {
        revision = undefined;
      }
    }
    const key = ServiceCalendar.cacheKey(base, serviceDate, revision);
    const nowMs = (options.now || Date.now)();
    const ttlMs = options.ttlMs ?? DEFAULT_SERVICE_STATUS_TTL_MS;
    const cached = ServiceCalendar.statusCache.get(key);
    if (!options.force && cached && isFreshServiceStatus(
      { ...cached, trainCode: base, serviceDate, source: 'memory' },
      nowMs,
      ttlMs,
    )) {
      return cached.status;
    }

    let stored: ServiceStatusRecord | null = null;
    if (options.store) {
      try {
        stored = await options.store.read(base, serviceDate);
        // 路路通停运只是低优先级 tombstone，不能被它挡住 12306 复核。
        if (!options.force && stored && stored.source === '12306' &&
            isFreshServiceStatus(stored, nowMs, ttlMs)) {
          const record = stored as ServiceStatusRecord;
          ServiceCalendar.statusCache.set(key, {
            status: record.status,
            checkedAt: record.checkedAt,
            attempts: record.attempts,
            lastAttemptAt: record.lastAttemptAt,
          });
          return record.status;
        }
      } catch (_error) {
        // 持久化层失败不阻止在线核验。
      }
    }

    let result = RunStatus.Unknown;
    try {
      if (!bridge.capabilities.canNetwork) return RunStatus.Unknown;
      if (options.onNetworkCheck) options.onNetworkCheck();
      const body = 'trainCode=' + encodeURIComponent(base) + '&queryDate=' +
        dateKey(date.getFullYear(), date.getMonth() + 1, date.getDate());
      const json = await ServiceCalendar.post(
        bridge,
        DIAGRAM_URL,
        body,
        options.timeoutMs ?? STATUS_TIMEOUT_MS,
      );
      const list = /"running_list"\s*:\s*\[([^\]]*)\]/.exec(json);
      if (list) {
        const matches = ServiceCalendar.jsonObjects(list[1]);
        const day = dateKey(date.getFullYear(), date.getMonth() + 1, date.getDate());
        for (let i = 0; i < matches.length; i++) {
          const d = ServiceCalendar.jsonString(matches[i], 'date');
          const flag = ServiceCalendar.jsonString(matches[i], 'flag');
          if (d === day && flag === '0') {
            result = RunStatus.Stopped;
            break;
          }
          if (d === day && flag === '1') result = RunStatus.Running;
        }
      }
    } catch (_error) {
      result = RunStatus.Unknown;
    }
    if (result !== RunStatus.Unknown) {
      const record: ServiceStatusRecord = {
        trainCode: base,
        serviceDate,
        status: result,
        checkedAt: nowMs,
        source: '12306',
        attempts: 0,
        lastAttemptAt: nowMs,
        snapshotRevision: revision,
        trainNo: stored?.trainNo,
      };
      ServiceCalendar.statusCache.set(key, {
        status: result,
        checkedAt: nowMs,
        attempts: 0,
        lastAttemptAt: nowMs,
      });
      if (options.store) {
        try {
          await options.store.write(record);
        } catch (_error) {
          // 状态仍然可用于本次进程内查询。
        }
      }
    } else if (bridge.capabilities.canNetwork) {
      // Unknown 也要有负缓存：否则同一轮几十个候选车次会反复请求同一个失败接口。
      const record: ServiceStatusRecord = {
        trainCode: base,
        serviceDate,
        status: RunStatus.Unknown,
        checkedAt: nowMs,
        source: '12306',
        attempts: (stored?.attempts || 0) + 1,
        lastAttemptAt: nowMs,
        snapshotRevision: revision,
        trainNo: stored?.trainNo,
      };
      ServiceCalendar.statusCache.set(key, {
        status: RunStatus.Unknown,
        checkedAt: nowMs,
        attempts: record.attempts,
        lastAttemptAt: nowMs,
      });
      if (options.store) {
        try {
          await options.store.write(record);
        } catch (_error) {
          // 负缓存只影响本次限流，不阻止离线搜索。
        }
      }
    } else {
      ServiceCalendar.statusCache.delete(key);
    }
    return result;
  }

  /** 批量核验，只返回确定停运的基本车次；6 路并发与原版一致。 */
  static async findStopped(
    codes: string[],
    date: Date,
    bridge: PlatformBridge,
    options: ServiceCalendarCheckOptions = {},
  ): Promise<Set<string>> {
    const statuses = await ServiceCalendar.checkMany(codes, date, bridge, options);
    const stopped = new Set<string>();
    statuses.forEach((status, code) => {
      if (status === RunStatus.Stopped) stopped.add(code);
    });
    return stopped;
  }

  /** 批量核验并返回每趟车的开行状态，供主动同步命令统计与落盘。 */
  static async statuses(
    codes: string[],
    date: Date,
    bridge: PlatformBridge,
    options: ServiceCalendarCheckOptions = {},
  ): Promise<Map<string, RunStatus>> {
    return ServiceCalendar.checkMany(codes, date, bridge, options);
  }

  /**
   * 批量核验并返回所有“未确认开行”的车次（停运 + 未知）。
   *
   * 路路通已标记停运的车次只有在 12306 明确返回 Running 时才能恢复；
   * 网络失败或 12306 未收录都保持排除，避免把低优先级 tombstone 洗白。
   */
  static async findNotRunning(
    codes: string[],
    date: Date,
    bridge: PlatformBridge,
    options: ServiceCalendarCheckOptions = {},
  ): Promise<Set<string>> {
    const statuses = await ServiceCalendar.checkMany(codes, date, bridge, options);
    const excluded = new Set<string>();
    statuses.forEach((status, code) => {
      if (status !== RunStatus.Running) excluded.add(code);
    });
    return excluded;
  }

  /** 批量核验的基础实现：先内存 / 持久化缓存，再对缺口联网。 */
  private static async checkMany(
    codes: string[],
    date: Date,
    bridge: PlatformBridge,
    options: ServiceCalendarCheckOptions = {},
  ): Promise<Map<string, RunStatus>> {
    const result = new Map<string, RunStatus>();
    if (!codes || codes.length === 0) return result;
    const unique = new Set<string>();
    for (let i = 0; i < codes.length; i++) {
      const c = ServiceCalendar.baseCode(codes[i]);
      if (c) unique.add(c);
    }
    if (unique.size === 0) return result;
    let array = Array.from(unique);
    const nowMs = (options.now || Date.now)();
    const ttlMs = options.ttlMs ?? DEFAULT_SERVICE_STATUS_TTL_MS;
    const serviceDate = isoDate(date);
    let revision = options.revision;
    if (revision === undefined && options.store?.revisionOf) {
      try {
        revision = await options.store.revisionOf(serviceDate);
      } catch (_error) {
        revision = undefined;
      }
    }
    const checkOptions = revision === undefined
      ? options
      : { ...options, revision };
    const pending: string[] = [];
    for (let i = 0; i < array.length; i++) {
      const code = array[i];
      const cached = ServiceCalendar.statusCache.get(
        ServiceCalendar.cacheKey(code, serviceDate, revision),
      );
      if (!options.force && cached && isFreshServiceStatus(
        { ...cached, trainCode: code, serviceDate, source: 'memory' },
        nowMs,
        ttlMs,
      )) {
        result.set(code, cached.status);
      } else {
        pending.push(code);
      }
    }
    if (!options.force && options.store?.readMany && pending.length > 0) {
      try {
        const stored = await options.store.readMany(pending, serviceDate);
        const remaining: string[] = [];
        for (let i = 0; i < pending.length; i++) {
          const code = pending[i];
          const record = stored.get(code) || null;
          if (!record || record.source !== '12306' || !isFreshServiceStatus(record, nowMs, ttlMs)) {
            remaining.push(code);
            continue;
          }
          const fresh = record as ServiceStatusRecord;
          ServiceCalendar.statusCache.set(
            ServiceCalendar.cacheKey(code, serviceDate, revision),
            {
              status: fresh.status,
              checkedAt: fresh.checkedAt,
              attempts: fresh.attempts,
              lastAttemptAt: fresh.lastAttemptAt,
            },
          );
          result.set(code, fresh.status);
        }
        pending.splice(0, pending.length, ...remaining);
      } catch (_error) {
        // 批量读取失败时退回逐条核验。
      }
    }
    array = pending;
    if (array.length === 0) return result;
    let cursor = 0;
    const workers: Promise<void>[] = [];
    const lanes = Math.min(
      Math.max(1, Math.floor(options.concurrency ?? STATUS_CONCURRENCY)),
      array.length,
    );
    for (let w = 0; w < lanes; w++) {
      workers.push((async () => {
        while (cursor < array.length) {
          const index = cursor++;
          result.set(
            array[index],
            await ServiceCalendar.check(array[index], date, bridge, checkOptions),
          );
        }
      })());
    }
    await Promise.all(workers);
    return result;
  }

  /** 车次搜索接口枚举（车站大屏不可用时备用），按前缀递归拆分。 */
  static async discover(
    date: Date,
    bridge: PlatformBridge,
    log: (s: string) => void = () => undefined,
  ): Promise<{ trains: DiscoveredTrain[]; queried: number }> {
    const day = dateKey(date.getFullYear(), date.getMonth() + 1, date.getDate());
    const found = new Map<string, DiscoveredTrain>();
    let queue = ['G', 'D', 'C', 'Z', 'T', 'K', 'V', 'N', 'Y', 'X', 'S', 'L'];
    let queried = 0;
    for (let depth = 0; depth < 5 && queue.length > 0; depth++) {
      const next: string[] = [];
      for (let i = 0; i < queue.length; i++) {
        const prefix = queue[i];
        const json = await ServiceCalendar.getTextWithRetry(
          bridge, SEARCH_URL + '?date=' + day + '&keyword=' + encodeURIComponent(prefix), 12000, 4, log);
        queried++;
        if (json) {
          const objects = ServiceCalendar.jsonObjects(json);
          let count = 0;
          for (let k = 0; k < objects.length; k++) {
            const code = ServiceCalendar.jsonString(objects[k], 'station_train_code');
            if (!code) continue;
            count++;
            const base = ServiceCalendar.baseCode(code);
            if (!base) continue;
            let t = found.get(base);
            if (!t) {
              t = { code: base, trainNo: '', from: '', to: '', stopLines: [] };
              found.set(base, t);
            }
            if (!t.trainNo) t.trainNo = ServiceCalendar.jsonString(objects[k], 'train_no');
            if (!t.from) t.from = ServiceCalendar.cleanStation(ServiceCalendar.jsonString(objects[k], 'from_station'));
            if (!t.to) t.to = ServiceCalendar.cleanStation(ServiceCalendar.jsonString(objects[k], 'to_station'));
          }
          if (count >= 200 && prefix.length < 6) {
            for (let d = 0; d <= 9; d++) next.push(prefix + d);
          }
        }
        if (queried % 40 === 0) log('正在枚举 12306 车次清单：已查 ' + queried + ' 次，找到 ' + found.size + ' 趟 ...');
        await bridge.sleep(140);
      }
      queue = next;
    }
    const trains = Array.from(found.values()).sort((a, b) => a.code < b.code ? -1 : (a.code > b.code ? 1 : 0));
    log('12306 当天车次清单：' + trains.length + ' 趟（查询 ' + queried + ' 次）');
    return { trains, queried };
  }

  /** 站名 → 电报码，来自路路通 runtime/station_name.js。 */
  static async readTelecodes(bridge: PlatformBridge, runtimeDir: string): Promise<Map<string, string>> {
    try {
      const path = joinPath(runtimeDir, 'station_name.js');
      if (!(await bridge.exists(path))) return new Map();
      return parseStationNameIndex(await bridge.readText(path));
    } catch (_error) {
      // 电报码文件缺失时 DiscoverByStations 直接返回空
      return new Map();
    }
  }

  /**
   * 按车次前缀从 12306 车次搜索接口补 `train_no`，只补给定车次。
   *
   * 不枚举全国车次：调用方只传本次真正见过的车次，`budget` 限制前缀请求数，
   * 没补到的车次留给后续查询继续补。`train_no` 是稳定身份，显示车次号只是索引。
   */
  static async fetchTrainNumbers(
    codes: string[],
    date: Date,
    bridge: PlatformBridge,
    options: {
      budget?: number;
      log?: (line: string) => void;
      /** 每发出一个前缀请求调用一次，调用方用它扣减共享预算。 */
      onQuery?: () => void;
    } = {},
  ): Promise<Map<string, string>> {
    const found = new Map<string, string>();
    const wanted = new Set<string>();
    for (let i = 0; i < codes.length; i++) {
      const code = ServiceCalendar.baseCode(codes[i]);
      if (code) wanted.add(code);
    }
    if (wanted.size === 0 || !bridge.capabilities.canNetwork) return found;
    const day = dateKey(date.getFullYear(), date.getMonth() + 1, date.getDate());
    const log = options.log || (() => undefined);
    let budget = Math.max(0, Math.floor(options.budget ?? 12));
    let queried = 0;
    const queriedPrefixes = new Set<string>();

    // 先按短前缀合并请求；没覆盖到的再逐级加长前缀，仍受总预算约束。
    for (const length of [2, 3, 4]) {
      if (budget <= 0) break;
      const groups = new Map<string, string[]>();
      wanted.forEach((code) => {
        if (found.has(code)) return;
        const prefix = code.slice(0, Math.min(length, code.length));
        if (queriedPrefixes.has(prefix)) return;
        const list = groups.get(prefix);
        if (list) list.push(code);
        else groups.set(prefix, [code]);
      });
      if (groups.size === 0) break;
      const prefixes = Array.from(groups.keys()).sort((a, b) => {
        const count = (groups.get(b) as string[]).length - (groups.get(a) as string[]).length;
        return count !== 0 ? count : (a < b ? -1 : (a > b ? 1 : 0));
      });
      for (const prefix of prefixes) {
        if (budget <= 0) break;
        budget--;
        queried++;
        if (options.onQuery) options.onQuery();
        queriedPrefixes.add(prefix);
        const json = await ServiceCalendar.getTextWithRetry(
          bridge,
          SEARCH_URL + '?date=' + day + '&keyword=' + encodeURIComponent(prefix),
          12000,
          3,
          log,
        );
        if (json) {
          const objects = ServiceCalendar.jsonObjects(json);
          for (let i = 0; i < objects.length; i++) {
            const code = ServiceCalendar.baseCode(
              ServiceCalendar.jsonString(objects[i], 'station_train_code'),
            );
            const trainNo = ServiceCalendar.jsonString(objects[i], 'train_no');
            if (!code || !trainNo || !wanted.has(code)) continue;
            found.set(code, trainNo);
          }
        }
        if (queried % 20 === 0) {
          log('12306 车次身份：已查 ' + queried + ' 个前缀，补到 ' + found.size + ' 趟');
        }
        await bridge.sleep(140);
      }
    }
    return found;
  }

  /** 车站大屏补录：结果按日期缓存到 runtime/12306_codes_{day}.txt。 */
  static async discoverByStations(
    date: Date,
    stationNames: string[],
    bridge: PlatformBridge,
    runtimeDir: string,
    log: (s: string) => void = () => undefined,
    options: { cache?: boolean } = {},
  ): Promise<{
    trains: DiscoveredTrain[];
    queried: number;
    byStation: Map<string, Set<string>>;
    byStationName: Map<string, Set<string>>;
  }> {
    const useCache = options.cache !== false;
    const day = dateKey(date.getFullYear(), date.getMonth() + 1, date.getDate());
    const cacheFile = joinPath(runtimeDir, '12306_codes_' + day + '.txt');
    const byStation = new Map<string, Set<string>>();
    const cached = useCache
      ? await ServiceCalendar.readDiscoveryCache(bridge, cacheFile)
      : null;
    const byStationName = new Map<string, Set<string>>();
    if (cached) {
      await ServiceCalendar.readStationCache(bridge, cacheFile + '.stations', byStation);
      const telecodes = await ServiceCalendar.readTelecodes(bridge, runtimeDir);
      for (let i = 0; i < stationNames.length; i++) {
        const name = stationNames[i];
        const tele = telecodes.get(name);
        const codes = tele ? byStation.get(tele) : undefined;
        if (codes) byStationName.set(name, codes);
      }
      log('使用当天 12306 车次清单缓存（' + cached.length + ' 趟）');
      return { trains: cached, queried: 0, byStation, byStationName };
    }

    const telecodes = await ServiceCalendar.readTelecodes(bridge, runtimeDir);
    const found = new Map<string, DiscoveredTrain>();
    const used = new Set<string>();
    let queried = 0;
    for (let i = 0; i < stationNames.length && used.size < 160; i++) {
      const name = stationNames[i];
      const tele = telecodes.get(name);
      if (!tele || used.has(tele)) continue;
      used.add(tele);
      const body = 'train_start_date=' + day + '&train_station_code=' + tele;
      const json = await ServiceCalendar.postWithRetry(bridge, STATION_URL, body, 12000, 3);
      queried++;
      if (json) {
        const block = /"data"\s*:\s*\[([\s\S]*?)\]/.exec(json);
        if (block) {
          const stationCodes = new Set<string>();
          byStation.set(tele, stationCodes);
          const objects = ServiceCalendar.jsonObjects(block[1]);
          for (let k = 0; k < objects.length; k++) {
            const code = ServiceCalendar.jsonString(objects[k], 'station_train_code');
            if (!code) continue;
            const base = ServiceCalendar.baseCode(code);
            if (!base) continue;
            stationCodes.add(base);
            let t = found.get(base);
            if (!t) {
              t = { code: base, trainNo: '', from: '', to: '', stopLines: [] };
              found.set(base, t);
            }
            if (!t.trainNo) t.trainNo = ServiceCalendar.jsonString(objects[k], 'train_no');
            if (!t.from) t.from = ServiceCalendar.cleanStation(ServiceCalendar.jsonString(objects[k], 'start_station_name'));
            if (!t.to) t.to = ServiceCalendar.cleanStation(ServiceCalendar.jsonString(objects[k], 'end_station_name'));
          }
        }
      }
      if (queried % 30 === 0) log('车站大屏已查 ' + queried + ' 站，发现 ' + found.size + ' 趟车 ...');
      await bridge.sleep(70);
    }
    for (let i = 0; i < stationNames.length; i++) {
      const name = stationNames[i];
      const tele = telecodes.get(name);
      const codes = tele ? byStation.get(tele) : undefined;
      if (codes) byStationName.set(name, codes);
    }
    if (found.size === 0) return { trains: [], queried, byStation, byStationName };
    const trains = Array.from(found.values()).sort((a, b) => a.code < b.code ? -1 : (a.code > b.code ? 1 : 0));
    if (useCache) {
      await ServiceCalendar.writeDiscoveryCache(bridge, cacheFile, trains);
      await ServiceCalendar.writeStationCache(bridge, cacheFile + '.stations', byStation);
    }
    log('12306 车站大屏共发现 ' + trains.length + ' 趟车（查询 ' + queried + ' 站）');
    return { trains, queried, byStation, byStationName };
  }

  /** 按 12306 车次编号取沿途停站，产出 "站名\t到\t发" 行。 */
  static async fetchStops(trainNo: string, date: Date, bridge: PlatformBridge): Promise<string[]> {
    if (!trainNo) return [];
    const url = DETAIL_URL + '?train_no=' + encodeURIComponent(trainNo) +
      '&from_station_telecode=BBB&to_station_telecode=BBB&depart_date=' + isoDate(date);
    const json = await ServiceCalendar.getTextWithRetry(bridge, url, 12000, 3, () => undefined);
    if (!json) return [];
    const block = /"data"\s*:\s*\{\s*"data"\s*:\s*\[([\s\S]*?)\]\s*\}\s*,\s*"messages"/.exec(json);
    const scope = block ? block[1] : json;
    const objects = ServiceCalendar.jsonObjects(scope);
    const stops: string[][] = [];
    for (let i = 0; i < objects.length; i++) {
      const name = ServiceCalendar.cleanStation(ServiceCalendar.jsonString(objects[i], 'station_name'));
      if (!name) continue;
      let a = parseHm(ServiceCalendar.jsonString(objects[i], 'arrive_time'));
      let d = parseHm(ServiceCalendar.jsonString(objects[i], 'start_time'));
      if (a < 0) a = d;
      if (d < 0) d = a;
      if (a < 0 || d < 0) continue;
      const dwellMatch = /(\d+)/.exec(ServiceCalendar.jsonString(objects[i], 'stopover_time'));
      if (d < a) d += 1440;
      stops.push([name, ServiceCalendar.hm(a), ServiceCalendar.hm(d % 1440)]);
    }
    const lines: string[] = [];
    for (let i = 0; i < stops.length; i++) lines.push(stops[i][0] + '\t' + stops[i][1] + '\t' + stops[i][2]);
    return lines;
  }

  // ---------- 内部工具 ----------

  private static hm(minutes: number): string {
    const m = ((minutes % 1440) + 1440) % 1440;
    const h = Math.floor(m / 60);
    const mm = m % 60;
    return (h < 10 ? '0' + h : '' + h) + ':' + (mm < 10 ? '0' + mm : '' + mm);
  }

  private static cleanStation(s: string): string {
    return normalizeStationName(s);
  }

  private static jsonObjects(text: string): string[] {
    const re = /\{[^{}]*\}/g;
    const out: string[] = [];
    let m: RegExpExecArray | null;
    while ((m = re.exec(text)) !== null) out.push(m[0]);
    return out;
  }

  private static jsonString(obj: string, key: string): string {
    const re = new RegExp('"' + key + '"\\s*:\\s*"([^"\\\\]*(?:\\\\.[^"\\\\]*)*)"');
    const m = re.exec(obj);
    if (!m) return '';
    return m[1].replace(/\\"/g, '"').replace(/\\\\/g, '\\').trim();
  }

  private static async get(bridge: PlatformBridge, url: string, timeout: number): Promise<string> {
    const resp = await bridge.http(httpGet(url, timeout));
    return resp.ok || resp.text ? resp.text.replace(/^\uFEFF/, '') : '';
  }

  private static async post(bridge: PlatformBridge, url: string, body: string, timeout: number): Promise<string> {
    const resp = await bridge.http(httpPost(url, body, timeout));
    return resp.ok || resp.text ? resp.text.replace(/^\uFEFF/, '') : '';
  }

  private static async getTextWithRetry(
    bridge: PlatformBridge, url: string, timeout: number, attempts: number,
    log: (s: string) => void,
  ): Promise<string> {
    for (let i = 0; i < attempts; i++) {
      try {
        const text = await ServiceCalendar.get(bridge, url, timeout);
        if (text) return text;
      } catch (error) {
        if (i === attempts - 1) log('12306 请求失败（' + url + '）：' + String(error));
      }
      if (i < attempts - 1) await bridge.sleep(500 * (i + 1));
    }
    return '';
  }

  private static async postWithRetry(
    bridge: PlatformBridge, url: string, body: string, timeout: number, attempts: number,
  ): Promise<string> {
    for (let i = 0; i < attempts; i++) {
      try {
        const json = await ServiceCalendar.post(bridge, url, body, timeout);
        if (json.indexOf('"data":') >= 0) return json;
        if (json.indexOf('M0003') >= 0 && i < attempts - 1) {
          await bridge.sleep(400);
          continue;
        }
        return json;
      } catch (_error) {
        if (i < attempts - 1) await bridge.sleep(400 * (i + 1));
      }
    }
    return '';
  }

  private static async readDiscoveryCache(bridge: PlatformBridge, path: string): Promise<DiscoveredTrain[] | null> {
    try {
      if (!(await bridge.exists(path))) return null;
      const list: DiscoveredTrain[] = [];
      const lines = splitLines(await bridge.readText(path));
      for (let i = 0; i < lines.length; i++) {
        const p = lines[i].split('\t');
        if (p.length < 2 || !p[0].trim()) continue;
        list.push({
          code: p[0].trim(), trainNo: p[1].trim(),
          from: p.length > 2 ? p[2].trim() : '', to: p.length > 3 ? p[3].trim() : '', stopLines: [],
        });
      }
      return list.length > 1000 ? list : null;
    } catch (_error) {
      return null;
    }
  }

  private static async writeDiscoveryCache(bridge: PlatformBridge, path: string, list: DiscoveredTrain[]): Promise<void> {
    try {
      const lines: string[] = [];
      for (let i = 0; i < list.length; i++) {
        lines.push(list[i].code + '\t' + list[i].trainNo + '\t' + list[i].from + '\t' + list[i].to);
      }
      await bridge.writeText(path, lines.join('\r\n') + '\r\n', false);
    } catch (_error) {
      // 缓存失败不影响本次结果
    }
  }

  private static async writeStationCache(bridge: PlatformBridge, path: string, byStation: Map<string, Set<string>>): Promise<void> {
    try {
      const lines: string[] = [];
      byStation.forEach((codes, tele) => lines.push(tele + '\t' + Array.from(codes).join(',')));
      await bridge.writeText(path, lines.join('\r\n') + '\r\n', false);
    } catch (_error) {
      // 缓存失败不影响本次结果
    }
  }

  private static async readStationCache(bridge: PlatformBridge, path: string, byStation: Map<string, Set<string>>): Promise<void> {
    try {
      if (!(await bridge.exists(path))) return;
      const lines = splitLines(await bridge.readText(path));
      for (let i = 0; i < lines.length; i++) {
        const tab = lines[i].indexOf('\t');
        if (tab <= 0) continue;
        const tele = lines[i].slice(0, tab).trim();
        const set = new Set<string>();
        const codes = lines[i].slice(tab + 1).split(',');
        for (let k = 0; k < codes.length; k++) if (codes[k].trim()) set.add(codes[k].trim());
        byStation.set(tele, set);
      }
    } catch (_error) {
      // 缓存失败不影响本次结果
    }
  }
}

export type { RunStatusType };
