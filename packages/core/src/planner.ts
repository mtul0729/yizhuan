import type { TimetableData } from './timetable';
import type {
  SearchOptions, BanRule, Leg, CityLeg, SequenceItem,
} from './types';
import {
  hasArrivalLimit, isCityLeg, isLeg, Journey, passArrivalAt, passArrivalLimit, passBedRuleForCode,
  passDepartureLimit, passMaxArrivalDays, passMustPassStations,
} from './types';
import { formatHmWithDay, parseIntStrict } from './text';
import { buildJourneyView, journeyViewText } from './journeyView';
import { stationDeparturesOf } from './stationIndex';
import { ServiceCalendar } from './serviceCalendar';
import {
  PLANNER_CACHE_VERSION,
  decodePlannerResult,
  encodePlannerResult,
  seatRulesCacheKey,
  timetableCacheKey,
} from './plannerCache';
import type { PlannerResultCache } from './plannerCache';
import {
  FRONTIER_CACHE_VERSION,
  decodeFrontierState,
  encodeFrontier,
} from './plannerFrontier';
import type { PlannerFrontierCache } from './plannerFrontier';
import { Label, NO_DEPART } from './plannerLabel';
import type { Frontier, Rounds } from './plannerLabel';

const DEFAULT_MAX_LABELS = 12;
const CITY_PASSES = 3;
const NO_STOP = 0x7fffffff;
/**
 * 终点候选安全上限：远高于产品 `resultLimit` 上限 200，只用于防止极端数据
 * 撑爆前沿与持久缓存，不参与正常截断。
 */
const MAX_TERMINAL_LABELS = 1000;
/** 每个 Planner 实例最多缓存几组规划结果，够覆盖同一天的相似查询。 */
const PLAN_CACHE_LIMIT = 32;
/** 轮次前沿比候选池大得多，只保留最近两个起点，避免内存随查询数膨胀。 */
const FRONTIER_CACHE_LIMIT = 2;

/** 缓存命中时返回副本，避免调用方改标签或行程影响下一次查询。 */
function cloneJourney(source: Journey): Journey {
  const copy = new Journey();
  const legs = source.legs.map((leg) => ({ ...leg }));
  const byOriginal = new Map<Leg, Leg>();
  for (let i = 0; i < source.legs.length; i++) byOriginal.set(source.legs[i], legs[i]);
  copy.legs = legs;
  copy.cityLegs = source.cityLegs.map((leg) => ({ ...leg }));
  copy.sequence = source.sequence.map((item) =>
    (isLeg(item) ? byOriginal.get(item) || { ...item } : { ...item }));
  copy.firstDep = source.firstDep;
  copy.arrival = source.arrival;
  copy.highSpeedLegs = source.highSpeedLegs;
  return copy;
}

function clampMaxLabels(value: number): number {
  if (!Number.isFinite(value)) return DEFAULT_MAX_LABELS;
  return Math.max(1, Math.floor(value));
}

export interface SearchResult {
  journeys: Journey[];
  stats: string;
}

export interface PlannerOptions {
  /** 默认开启；关闭后回到全表扫描，仅用于等价性测试与性能对照。 */
  stationIndex?: boolean;
  /** 每次查询的默认每站标签上限；单次查询可覆盖。 */
  maxLabels?: number;
  /** 跨进程复用最终候选池。 */
  cache?: PlannerResultCache;
  /** 跨进程恢复轮次前沿；只缓存展开状态，最终候选仍按终点重新组装。 */
  frontierCache?: PlannerFrontierCache;
}

/** 查询级规划档位；只影响标签截断，不改变搜索语义与排序。 */
export interface PlanProfile {
  maxLabels: number;
}

export interface PlannerCacheStats {
  size: number;
  hits: number;
  misses: number;
  frontierSize: number;
  frontierHits: number;
  frontierMisses: number;
  frontierPersistentHits: number;
  frontierPersistentMisses: number;
  persistentHits: number;
  persistentMisses: number;
}

export class Planner {
  private data: TimetableData;
  private lastRounds: Rounds = [];
  private originId: number = -1;
  private useStationIndex: boolean;
  private readonly defaultMaxLabels: number;
  private readonly planCache = new Map<string, SearchResult>();
  private planCacheHits = 0;
  private planCacheMisses = 0;
  private readonly frontierCache = new Map<string, Frontier>();
  private frontierCacheHits = 0;
  private frontierCacheMisses = 0;
  private readonly persistentCache: PlannerResultCache | null;
  private readonly persistentFrontierCache: PlannerFrontierCache | null;
  private readonly dataCacheKey: string;
  private persistentCacheHits = 0;
  private persistentCacheMisses = 0;
  private frontierPersistentHits = 0;
  private frontierPersistentMisses = 0;

  constructor(data: TimetableData, options: PlannerOptions = {}) {
    this.data = data;
    this.useStationIndex = options.stationIndex !== false;
    this.defaultMaxLabels = clampMaxLabels(options.maxLabels ?? DEFAULT_MAX_LABELS);
    this.persistentCache = options.cache || null;
    this.persistentFrontierCache = options.frontierCache || null;
    this.dataCacheKey = this.persistentCache || this.persistentFrontierCache
      ? timetableCacheKey(data)
      : '';
  }

  /** 规划缓存计数，供诊断与回归测试使用；不参与搜索语义。 */
  cacheStats(): PlannerCacheStats {
    return {
      size: this.planCache.size,
      hits: this.planCacheHits,
      misses: this.planCacheMisses,
      frontierSize: this.frontierCache.size,
      frontierHits: this.frontierCacheHits,
      frontierMisses: this.frontierCacheMisses,
      frontierPersistentHits: this.frontierPersistentHits,
      frontierPersistentMisses: this.frontierPersistentMisses,
      persistentHits: this.persistentCacheHits,
      persistentMisses: this.persistentCacheMisses,
    };
  }

  search(
    fromId: number,
    toId: number,
    opt: SearchOptions,
    profile?: PlanProfile,
  ): SearchResult {
    const maxLabels = this.resolveMaxLabels(profile);
    const result = this.cachedSearchCore(fromId, toId, opt, false, maxLabels);
    const journeys = result.journeys;
    for (let i = 0; i < journeys.length; i++) this.countHighSpeed(journeys[i], opt);
    journeys.sort(Planner.durationCompare);
    return {
      journeys: journeys.length > opt.topK ? journeys.slice(0, opt.topK) : journeys,
      stats: result.stats,
    };
  }

  static durationCompare(a: Journey, b: Journey): number {
    let c = a.duration() - b.duration();
    if (c !== 0) return c;
    c = a.transferCount() - b.transferCount();
    if (c !== 0) return c;
    return b.firstDep - a.firstDep;
  }

  private countHighSpeed(j: Journey, opt: SearchOptions): void {
    const set = opt.highSpeedTypes && opt.highSpeedTypes.size > 0
      ? opt.highSpeedTypes
      : new Set<string>(['X', 'G', 'D', 'C', 'S']);
    let hs = 0;
    for (let i = 0; i < j.legs.length; i++) {
      if (set.has(this.data.trains[j.legs[i].trainId].typeChar)) hs++;
    }
    j.highSpeedLegs = hs;
  }

  /**
   * 规划结果缓存：只按影响标签搜索的参数做键，`topK` 等后处理参数不参与，
   * 所以改显示条数可以复用同一份候选池。
   * 缓存挂在 Planner 实例上，随日期窗口重建一起失效。
   */
  private cachedSearchCore(
    fromId: number,
    toId: number,
    opt: SearchOptions,
    biasHs: boolean,
    maxLabels: number,
  ): SearchResult {
    const key = this.planCacheKey(fromId, toId, opt, biasHs, maxLabels);
    const hit = this.planCache.get(key);
    if (hit) {
      this.planCache.delete(key);
      this.planCache.set(key, hit);
      this.planCacheHits++;
      return { journeys: hit.journeys.map(cloneJourney), stats: hit.stats };
    }
    this.planCacheMisses++;

    if (this.persistentCache) {
      const persistentKey = PLANNER_CACHE_VERSION + '\u0001' + key;
      let raw: string | null = null;
      try {
        raw = this.persistentCache.get(this.dataCacheKey, persistentKey);
      } catch (_error) {
        raw = null;
      }
      if (raw) {
        const cached = decodePlannerResult(raw);
        if (cached) {
          this.persistentCacheHits++;
          this.rememberPlan(key, cached);
          return cached;
        }
        try {
          this.persistentCache.delete(this.dataCacheKey, persistentKey);
        } catch (_error) {
          // 坏缓存删除失败不阻塞查询。
        }
      }
      this.persistentCacheMisses++;
    }

    const result = this.searchCore(fromId, toId, opt, biasHs, maxLabels);
    this.rememberPlan(key, result);
    if (this.persistentCache) {
      const encoded = encodePlannerResult(result);
      if (encoded !== null) {
        try {
          this.persistentCache.set(
            this.dataCacheKey,
            PLANNER_CACHE_VERSION + '\u0001' + key,
            encoded,
          );
        } catch (_error) {
          // 持久化失败时本次查询照常返回，下一次再重算。
        }
      }
    }
    return result;
  }

  private rememberPlan(key: string, result: SearchResult): void {
    this.planCache.set(key, {
      journeys: result.journeys.map(cloneJourney),
      stats: result.stats,
    });
    if (this.planCache.size > PLAN_CACHE_LIMIT) {
      const oldest = this.planCache.keys().next().value;
      if (oldest !== undefined) this.planCache.delete(oldest);
    }
  }

  private planCacheKey(
    fromId: number,
    toId: number,
    opt: SearchOptions,
    biasHs: boolean,
    maxLabels: number,
  ): string {
    return [
      this.frontierCacheKey(fromId, opt, biasHs, maxLabels),
      'dest',
      toId,
      // 以下参数只影响终点候选的组装/过滤。时间窗与到达日上限已经
      // 进入前沿缓存键；这里保留它们，避免候选池键与前沿键的语义混用。
      opt.departLatest,
      opt.arriveEarliest,
      opt.arriveLatest,
      opt.arriveSameDay ? 1 : 0,
      opt.arriveNextDay ? 1 : 0,
      opt.maxArrivalDays,
      opt.anyTime ? 1 : 0,
      opt.mustPassStations.join(','),
      opt.allowOvernightTransfer ? 1 : 0,
    ].join('\u0001');
  }

  /**
   * 轮次前沿缓存只按“影响标签展开”的条件做键，不包含终点和终点后处理。
   * 同一出发站、同一约束下去查不同目的站时，可以直接复用已展开的全部轮次。
   */
  private frontierCacheKey(
    fromId: number,
    opt: SearchOptions,
    biasHs: boolean,
    maxLabels: number,
  ): string {
    return [
      fromId,
      biasHs ? 1 : 0,
      maxLabels,
      opt.maxTransfers,
      opt.minTransferMinutes,
      [...opt.allowedTypes].sort().join(','),
      opt.banned.slice().sort().join(','),
      [...opt.bannedSchedules].sort().join(','),
      opt.departEarliest,
      opt.departLatest,
      opt.arriveEarliest,
      opt.arriveLatest,
      opt.arriveSameDay ? 1 : 0,
      opt.arriveNextDay ? 1 : 0,
      opt.maxArrivalDays,
      opt.includeSameCityAtStart ? 1 : 0,
      opt.restrictTransfers ? 1 : 0,
      [...opt.transferStations].sort((a, b) => a - b).join(','),
      [...opt.highSpeedTypes].sort().join(','),
      opt.excludeNoHardSeat ? 1 : 0,
      opt.excludeAllSoftSleeper ? 1 : 0,
      opt.allowSameCityTransfer ? 1 : 0,
      opt.startMinutes,
      seatRulesCacheKey(opt.bedRules),
    ].join('\u0001');
  }

  private cachedFrontier(
    fromId: number,
    opt: SearchOptions,
    biasHs: boolean,
    maxLabels: number,
  ): Frontier {
    const key = this.frontierCacheKey(fromId, opt, biasHs, maxLabels);
    const hit = this.frontierCache.get(key);
    if (hit) {
      this.frontierCache.delete(key);
      this.frontierCache.set(key, hit);
      this.frontierCacheHits++;
      return hit;
    }
    this.frontierCacheMisses++;

    if (this.persistentFrontierCache) {
      const persistentKey = FRONTIER_CACHE_VERSION + '\u0001' + key;
      let raw: string | null = null;
      try {
        raw = this.persistentFrontierCache.getFrontier(this.dataCacheKey, persistentKey);
      } catch (_error) {
        raw = null;
      }
      if (raw) {
        const decoded = decodeFrontierState(
          raw, this.data.stations.length, this.data.trains.length,
        );
        if (decoded) {
          this.frontierPersistentHits++;
          const frontier: Frontier = {
            originId: fromId,
            rounds: decoded.rounds,
            terminalRounds: decoded.terminal,
          };
          this.rememberFrontier(key, frontier);
          return frontier;
        }
        try {
          this.persistentFrontierCache.deleteFrontier(this.dataCacheKey, persistentKey);
        } catch (_error) {
          // 坏缓存删除失败不阻塞查询。
        }
      }
      this.frontierPersistentMisses++;
    }

    const expanded = this.expandFrontier(fromId, opt, biasHs, maxLabels);
    const frontier: Frontier = {
      originId: fromId,
      rounds: expanded.rounds,
      terminalRounds: expanded.terminal,
    };
    this.rememberFrontier(key, frontier);
    if (this.persistentFrontierCache) {
      const encoded = encodeFrontier(frontier.rounds, frontier.terminalRounds);
      if (encoded !== null) {
        try {
          this.persistentFrontierCache.setFrontier(
            this.dataCacheKey,
            FRONTIER_CACHE_VERSION + '\u0001' + key,
            encoded,
          );
        } catch (_error) {
          // 持久化失败时本次查询照常返回，下一次再重算。
        }
      }
    }
    return frontier;
  }

  private rememberFrontier(key: string, frontier: Frontier): void {
    this.frontierCache.set(key, frontier);
    if (this.frontierCache.size > FRONTIER_CACHE_LIMIT) {
      const oldest = this.frontierCache.keys().next().value;
      if (oldest !== undefined) this.frontierCache.delete(oldest);
    }
  }

  private searchCore(
    fromId: number,
    toId: number,
    opt: SearchOptions,
    biasHs: boolean,
    maxLabels: number,
  ): SearchResult {
    const frontier = this.cachedFrontier(fromId, opt, biasHs, maxLabels);
    this.originId = frontier.originId;
    this.lastRounds = frontier.rounds;
    return this.assembleResult(frontier.terminalRounds ?? frontier.rounds, toId, opt);
  }

  private expandFrontier(
    fromId: number,
    opt: SearchOptions,
    biasHs: boolean,
    maxLabels: number,
  ): { rounds: Rounds; terminal: Rounds } {
    this.originId = fromId;
    const bans = Planner.parseBans(opt.banned);
    // 窗口模式里每个日期已经是独立车次实例，不能再“等一天上同一趟车”。
    const windowed = this.data.windowed;
    // 首段只能上查询日当天的车；后续服务日的快照只用于跨日换乘。
    const firstBoardLimit = windowed ? 1440 : Number.MAX_SAFE_INTEGER;
    const n = this.data.stations.length;
    const maxRounds = Math.max(0, opt.maxTransfers) + 1;
    const startTime = opt.startMinutes >= 0 ? opt.startMinutes : opt.departEarliest;

    const rounds: Rounds = [];
    const terminal: Rounds = [];
    for (let r = 0; r <= maxRounds; r++) {
      rounds.push(new Array<Label[] | undefined>(n));
      terminal.push(new Array<Label[] | undefined>(n));
    }

    const root = new Label();
    root.arr = startTime;
    root.firstDep = NO_DEPART;
    root.trips = 0;
    root.fromStart = true;
    this.addLabel(rounds[0], terminal[0], fromId, root, biasHs, maxLabels, opt);
    if (opt.includeSameCityAtStart) {
      this.expandCity(
        rounds[0], terminal[0], opt.minTransferMinutes, biasHs, maxLabels, opt,
      );
    }

    for (let r = 1; r <= maxRounds; r++) {
      const prev = rounds[r - 1];
      const cur = rounds[r];
      const terminalCur = terminal[r];
      const firstActive = this.useStationIndex ? this.firstActiveStop(prev) : null;
      for (let ti = 0; ti < this.data.trains.length; ti++) {
        const start = firstActive === null ? 0 : firstActive[ti];
        if (start === NO_STOP) continue;
        const t = this.data.trains[ti];
        if (!Planner.typeAllowed(t.typeChar, opt.allowedTypes)) continue;
        if (Planner.isBanned(t, bans, opt.bannedSchedules)) continue;
        if (!passBedRuleForCode(t.code, opt)) continue;

        let bestK = Number.MAX_SAFE_INTEGER;
        let bestPred: Label | null = null;
        let bestBoard = -1;

        for (let i = start; i < t.stopCount(); i++) {
          const sid = t.stopStation[i];
          if (bestBoard >= 0 && bestPred) {
            const nl = new Label();
            nl.arr = t.arr[i] + bestK * 1440;
            nl.trips = bestPred.trips + 1;
            nl.pred = bestPred;
            nl.trainId = ti;
            nl.boardIdx = bestBoard;
            nl.alightIdx = i;
            nl.dayOffset = bestK * 1440;
            nl.firstDep = bestPred.firstDep > NO_DEPART
              ? bestPred.firstDep
              : t.dep[bestBoard] + bestK * 1440;
            nl.fromStart = false;
            nl.hsLegs = bestPred.hsLegs + (Planner.isHighSpeed(t.typeChar, opt) ? 1 : 0);
            if (sid !== this.originId && !this.chainHasStation(bestPred, sid)) {
              this.addLabel(cur, terminalCur, sid, nl, biasHs, maxLabels, opt);
            }
          }

          const pl = prev[sid];
          if (!pl || pl.length === 0) continue;

          let pick0: Label | null = null;
          let pick1: Label | null = null;
          let pick1Day = Number.MAX_SAFE_INTEGER;
          for (let k = 0; k < pl.length; k++) {
            const cand = pl[k];
            if (!this.transferAllowed(cand, sid, opt)) continue;
            const ready = cand.arr + (cand.fromStart ? 0 : opt.minTransferMinutes);
            if (cand.fromStart && t.dep[i] >= firstBoardLimit) continue;
            if (ready <= t.dep[i]) {
              pick0 = Planner.betterPick(pick0, cand, biasHs);
            } else if (!windowed) {
              const day = Math.floor((ready - t.dep[i] + 1439) / 1440);
              if (day > 0 && (day < pick1Day ||
                (day === pick1Day && Planner.betterPick(pick1, cand, biasHs) === cand))) {
                pick1 = cand;
                pick1Day = day;
              }
            }
          }
          let pick: Label | null = windowed ? pick0 : (pick0 !== null ? pick0 : pick1);
          if (pick === null) continue;
          if (this.chainUsesTrain(pick, ti)) {
            pick = null;
            for (let k = 0; k < pl.length; k++) {
              const cand = pl[k];
              if (!this.transferAllowed(cand, sid, opt)) continue;
              if (cand.fromStart && t.dep[i] >= firstBoardLimit) continue;
              if (cand.arr + (cand.fromStart ? 0 : opt.minTransferMinutes) > t.dep[i]) continue;
              if (this.chainUsesTrain(cand, ti)) continue;
              pick = Planner.betterPick(pick, cand, biasHs);
            }
            if (pick === null) continue;
          }
          const readyFinal = pick.arr + (pick.fromStart ? 0 : opt.minTransferMinutes);
          const dayK = windowed
            ? 0
            : (readyFinal <= t.dep[i] ? 0 : Math.floor((readyFinal - t.dep[i] + 1439) / 1440));
          if (dayK < bestK || (dayK === bestK && (bestPred === null ||
            Planner.isBetterLabel(pick, bestPred, biasHs)))) {
            bestK = dayK;
            bestPred = pick;
            bestBoard = i;
          }
        }
      }

      if (opt.allowSameCityTransfer) {
        this.expandCity(
          cur, terminalCur, opt.minTransferMinutes, biasHs, maxLabels, opt,
        );
      }
    }

    return { rounds, terminal };
  }

  private assembleResult(rounds: Rounds, toId: number, opt: SearchOptions): SearchResult {
    const maxRounds = rounds.length - 1;
    const found: Journey[] = [];
    const seen = new Set<string>();
    const destinations = [toId];
    if (opt.includeSameCityAtDestination) {
      const links = this.data.stations[toId]?.links || [];
      for (let i = 0; i < links.length; i++) {
        if (links[i].to !== toId && destinations.indexOf(links[i].to) < 0) {
          destinations.push(links[i].to);
        }
      }
    }
    for (let r = 0; r <= maxRounds; r++) {
      for (let d = 0; d < destinations.length; d++) {
        const dest = rounds[r][destinations[d]];
        if (!dest) continue;
        for (let i = 0; i < dest.length; i++) {
          const j = this.buildJourney(dest[i]);
          if (!j || j.legs.length === 0) continue;
          if (opt.includeSameCityAtDestination) {
            const last = j.sequence[j.sequence.length - 1];
            if (last && !isLeg(last)) continue;
          }
          if (!this.passFilter(j, opt)) continue;
          if (!passMustPassStations(j, opt)) continue;
          const sig = j.signature();
          if (seen.has(sig)) continue;
          seen.add(sig);
          found.push(j);
        }
      }
    }
    found.sort(Planner.durationCompare);
    return { journeys: found, stats: '候选 ' + seen.size + ' 条' };
  }

  /**
   * 每轮只扫“上一轮有标签的站”所发车次，并记下该车最早的活跃停站。
   * 更早的停站没有可上车的标签，滚动逻辑也不会产生下车标签，跳过不改变结果。
   */
  private firstActiveStop(prev: Array<Label[] | undefined>): Int32Array {
    const index = stationDeparturesOf(this.data);
    const first = new Int32Array(this.data.trains.length);
    first.fill(NO_STOP);
    for (let sid = 0; sid < prev.length; sid++) {
      const labels = prev[sid];
      if (!labels || labels.length === 0) continue;
      const trains = index.train[sid];
      if (!trains) continue;
      const stops = index.stop[sid];
      for (let k = 0; k < trains.length; k++) {
        const ti = trains[k];
        const si = stops[k];
        if (si < first[ti]) first[ti] = si;
      }
    }
    return first;
  }

  /** 调试辅助：输出某站所有标签，便于与原版 --test 输出对照。 */
  describeLabels(stationId: number): string {
    const out: string[] = [];
    for (let r = 0; r < this.lastRounds.length; r++) {
      const list = this.lastRounds[r][stationId];
      if (!list) continue;
      for (let i = 0; i < list.length; i++) {
        const lb = list[i];
        let line = 'r' + r + ' arr=' + formatHmWithDay(lb.arr, 0) +
          ' fd=' + (lb.firstDep > NO_DEPART ? formatHmWithDay(lb.firstDep, 0) : '-') +
          ' trips=' + lb.trips + ' train=' +
          (lb.trainId >= 0 ? this.data.trains[lb.trainId].code : (lb.cityFrom >= 0 ? 'CITY' : 'ROOT'));
        line += ' chain=';
        let q: Label | null = lb;
        let guard = 0;
        while (q !== null && guard < 12) {
          line += (q.trainId >= 0 ? this.data.trains[q.trainId].code : (q.cityFrom >= 0 ? 'C' : 'R')) + '>';
          q = q.pred;
          guard++;
        }
        out.push(line);
      }
    }
    return out.join('\n') + (out.length > 0 ? '\n' : '');
  }

  private chainUsesTrain(label: Label, trainId: number): boolean {
    const group = this.data.trains[trainId].groupId;
    let p: Label | null = label;
    let guard = 0;
    while (p !== null && guard < 48) {
      if (p.trainId >= 0 && this.data.trains[p.trainId].groupId === group) return true;
      p = p.pred;
      guard++;
    }
    return false;
  }

  private transferAllowed(cand: Label, boardStation: number, opt: SearchOptions): boolean {
    if (!opt.restrictTransfers) return true;
    if (!opt.transferStations || opt.transferStations.size === 0) return true;
    if (cand.trips === 0) return true;
    let alight = -1;
    if (cand.trainId >= 0) alight = this.data.trains[cand.trainId].stopStation[cand.alightIdx];
    else if (cand.cityFrom >= 0) alight = cand.cityFrom;
    if (alight >= 0 && opt.transferStations.has(alight)) return true;
    return opt.transferStations.has(boardStation);
  }

  private passFilter(j: Journey, opt: SearchOptions): boolean {
    if (!passDepartureLimit(j, opt)) return false;
    // 到达上限统一走核心函数：未勾次日→钟点比较且 offset≤1；勾次日→必须次日到达。
    if (hasArrivalLimit(opt) && !passArrivalLimit(j, opt)) return false;
    if (!passMaxArrivalDays(j, opt)) return false;
    return true;
  }

  private buildJourney(last: Label): Journey | null {
    const chain: Label[] = [];
    let p: Label | null = last;
    let guard = 0;
    while (p !== null && guard < 64) {
      chain.push(p);
      p = p.pred;
      guard++;
    }
    chain.reverse();

    const j = new Journey();
    let firstDep = -1;
    for (let i = 0; i < chain.length; i++) {
      const lb = chain[i];
      if (lb.trainId >= 0) {
        const t = this.data.trains[lb.trainId];
        const leg: Leg = {
          trainId: lb.trainId,
          code: t.code,
          fromStation: t.stopStation[lb.boardIdx],
          toStation: t.stopStation[lb.alightIdx],
          depAbs: t.dep[lb.boardIdx] + lb.dayOffset,
          arrAbs: lb.arr,
          serviceDate: t.serviceDate,
        };
        if (firstDep < 0) firstDep = leg.depAbs;
        j.legs.push(leg);
        j.sequence.push(leg);
      } else if (lb.cityFrom >= 0) {
        const city: CityLeg = {
          fromStation: lb.cityFrom,
          toStation: lb.cityTo,
          endAbs: lb.arr,
          startAbs: lb.pred !== null ? lb.pred.arr : lb.arr - lb.cityMinutes,
          minutes: lb.cityMinutes,
          source: lb.citySource || undefined,
        };
        j.cityLegs.push(city);
        j.sequence.push(city);
      }
    }
    if (firstDep < 0) return null;
    j.firstDep = firstDep;
    j.arrival = last.arr;
    return j;
  }

  private expandCity(
    labels: Array<Label[] | undefined>,
    terminalLabels: Array<Label[] | undefined>,
    minTransfer: number,
    biasHs: boolean,
    maxLabels: number,
    opt: SearchOptions,
  ): void {
    for (let pass = 0; pass < CITY_PASSES; pass++) {
      let changed = false;
      for (let s = 0; s < labels.length; s++) {
        const src = labels[s];
        if (!src || src.length === 0) continue;
        const st = this.data.stations[s];
        if (!st || st.links.length === 0) continue;
        for (let li = 0; li < st.links.length; li++) {
          const link = st.links[li];
          for (let i = 0; i < src.length; i++) {
            const lb = src[i];
            const nl = new Label();
            nl.arr = lb.arr + link.minutes + (lb.fromStart ? 0 : minTransfer);
            nl.trips = lb.trips;
            nl.pred = lb;
            nl.firstDep = lb.firstDep;
            nl.cityFrom = s;
            nl.cityTo = link.to;
            nl.cityMinutes = link.minutes;
            nl.citySource = link.source || null;
            nl.fromStart = lb.fromStart;
            nl.hsLegs = lb.hsLegs;
            if (link.to !== this.originId && !this.chainHasStation(lb, link.to)) {
              if (this.addLabel(
                labels, terminalLabels, link.to, nl, biasHs, maxLabels, opt,
              )) changed = true;
            }
          }
        }
      }
      if (!changed) break;
    }
  }

  private addLabel(
    sets: Array<Label[] | undefined>,
    terminalSets: Array<Label[] | undefined>,
    sid: number,
    lbl: Label,
    biasHs: boolean,
    maxLabels: number,
    opt: SearchOptions,
  ): boolean {
    const changedIntermediate = this.insertLabel(
      sets, sid, lbl, biasHs, maxLabels,
      (label) => this.labelCanReachFeasibleFinal(label, opt),
    );
    const changedTerminal = this.insertLabel(
      terminalSets, sid, lbl, biasHs, MAX_TERMINAL_LABELS,
      (label) => this.labelCanDominateTerminal(label, opt),
    );
    return changedIntermediate || changedTerminal;
  }

  /**
   * 插入单个标签视图并做支配剪枝。
   *
   * 只有仍可能满足出口约束的标签才参与支配比较，避免一个会被时间窗过滤掉的
   * 标签淘汰合法候选；终点候选视图由调用方传入更大的安全上限。
   */
  private insertLabel(
    sets: Array<Label[] | undefined>,
    sid: number,
    lbl: Label,
    biasHs: boolean,
    cap: number,
    eligible: (label: Label) => boolean,
  ): boolean {
    if (!eligible(lbl)) return false;
    let list = sets[sid];
    if (!list) {
      list = [lbl];
      sets[sid] = list;
      return true;
    }
    for (let i = 0; i < list.length; i++) {
      const e = list[i];
      if (!eligible(e)) continue;
      if (e.arr <= lbl.arr && e.firstDep >= lbl.firstDep && e.trips <= lbl.trips &&
        (!biasHs || e.hsLegs >= lbl.hsLegs)) return false;
    }
    for (let i = list.length - 1; i >= 0; i--) {
      const e = list[i];
      if (!eligible(e)) continue;
      if (lbl.arr <= e.arr && lbl.firstDep >= e.firstDep && lbl.trips <= e.trips &&
        (!biasHs || lbl.hsLegs >= e.hsLegs)) list.splice(i, 1);
    }
    let pos = list.length;
    for (let i = 0; i < list.length; i++) {
      if (list[i].arr > lbl.arr) {
        pos = i;
        break;
      }
    }
    list.splice(pos, 0, lbl);
    if (list.length > cap) {
      let worst = 0;
      for (let i = 1; i < list.length; i++) {
        if (biasHs) {
          if (list[i].hsLegs < list[worst].hsLegs) {
            worst = i;
            continue;
          }
          if (list[i].hsLegs > list[worst].hsLegs) continue;
        }
        if (list[i].arr > list[worst].arr) worst = i;
        else if (list[i].arr === list[worst].arr && list[i].trips > list[worst].trips) worst = i;
      }
      list.splice(worst, 1);
    }
    return true;
  }

  /** 标签是否仍可能通向满足时间窗的终点。 */
  private labelCanReachFeasibleFinal(label: Label, opt: SearchOptions): boolean {
    if (label.firstDep <= NO_DEPART) return true;
    const clock = ((label.firstDep % 1440) + 1440) % 1440;
    if (clock < opt.departEarliest || clock > opt.departLatest) return false;
    const firstDay = Math.floor(label.firstDep / 1440);
    const latest = hasArrivalLimit(opt)
      ? Math.min((firstDay + 1) * 1440 + opt.arriveLatest,
        opt.maxArrivalDays * 1440 + 1439)
      : opt.maxArrivalDays * 1440 + 1439;
    return label.arr <= latest;
  }

  /** 终点候选是否有资格参与支配比较：必须已经构成满足出口的完整行程。 */
  private labelCanDominateTerminal(label: Label, opt: SearchOptions): boolean {
    if (!this.labelCanReachFeasibleFinal(label, opt)) return false;
    if (label.firstDep <= NO_DEPART) return false;
    if (hasArrivalLimit(opt) && !passArrivalAt(label.arr, label.firstDep, opt)) return false;
    return Math.floor(label.arr / 1440) <= opt.maxArrivalDays;
  }

  private resolveMaxLabels(profile?: PlanProfile): number {
    return clampMaxLabels(profile ? profile.maxLabels : this.defaultMaxLabels);
  }

  private chainHasStation(label: Label, stationId: number): boolean {
    let p: Label | null = label;
    let guard = 0;
    while (p !== null && guard < 48) {
      if (p.trainId >= 0) {
        if (this.data.trains[p.trainId].stopStation[p.alightIdx] === stationId) return true;
      } else if (p.cityFrom >= 0 && p.cityTo === stationId) {
        return true;
      }
      p = p.pred;
      guard++;
    }
    return false;
  }

  private static isHighSpeed(typeChar: string, opt: SearchOptions): boolean {
    return !!opt.highSpeedTypes && opt.highSpeedTypes.has(typeChar);
  }

  private static betterPick(current: Label | null, cand: Label, biasHs: boolean): Label {
    if (current === null) return cand;
    if (biasHs && cand.hsLegs !== current.hsLegs) return cand.hsLegs > current.hsLegs ? cand : current;
    return cand.firstDep > current.firstDep ? cand : current;
  }

  private static isBetterLabel(cand: Label, current: Label, biasHs: boolean): boolean {
    if (biasHs && cand.hsLegs !== current.hsLegs) return cand.hsLegs > current.hsLegs;
    return cand.firstDep > current.firstDep;
  }

  static typeAllowed(typeChar: string, allowed: Set<string>): boolean {
    if (!allowed || allowed.size === 0) return true;
    return allowed.has(typeChar);
  }

  static isBanned(
    t: {
      typeChar: string;
      numberValue: number;
      code?: string;
      serviceDate?: string;
    },
    bans: BanRule[],
    bannedSchedules?: ReadonlySet<string>,
  ): boolean {
    if (bannedSchedules && bannedSchedules.size > 0 && t.code) {
      const key = ServiceCalendar.scheduleKey(t.code, t.serviceDate || '');
      if (key && bannedSchedules.has(key)) return true;
    }
    for (let i = 0; i < bans.length; i++) {
      const b = bans[i];
      if (b.type !== t.typeChar) continue;
      if (b.matchAny) return true;
      if (t.numberValue >= b.min && t.numberValue <= b.max) return true;
    }
    return false;
  }

  /** "Z9830-9999" / "G1,G2" / "K" → BanRule[]。与普通搜索一致，Tail 不参与。 */
  static parseBans(raw: string[]): BanRule[] {
    const list: BanRule[] = [];
    if (!raw) return list;
    for (let i = 0; i < raw.length; i++) {
      const s = raw[i];
      if (!s) continue;
      const tokens = s.split(/[,，;；\s\t\r\n]+/).filter((x) => x.length > 0);
      for (let k = 0; k < tokens.length; k++) {
        const tok = tokens[k].trim().toUpperCase();
        if (!tok) continue;
        const type = tok.charAt(0);
        if (!/[A-Z]/.test(type)) continue;
        const rest = tok.slice(1);
        const rule: BanRule = { type, min: 0, max: 0, matchAny: false, tail: '' };
        if (!rest) {
          rule.matchAny = true;
          list.push(rule);
          continue;
        }
        const dash = rest.indexOf('-');
        if (dash < 0) {
          const num = parseIntStrict(rest);
          if (Number.isNaN(num)) continue;
          rule.min = num;
          rule.max = num;
        } else {
          let a = rest.slice(0, dash).trim();
          let b = rest.slice(dash + 1).trim();
          if (b && /[A-Z]/.test(b.charAt(0))) b = b.slice(1);
          const x = parseIntStrict(a);
          const y = parseIntStrict(b);
          if (Number.isNaN(x) || Number.isNaN(y)) continue;
          rule.min = Math.min(x, y);
          rule.max = Math.max(x, y);
        }
        list.push(rule);
      }
    }
    return list;
  }
}

/** 结果文本适配器：展示事实统一来自 JourneyView。 */
export class JourneyFormatter {
  static describe(j: Journey, data: TimetableData, index: number): string {
    return index + '）' + JourneyFormatter.describeBody(j, data);
  }

  static describeBody(j: Journey, data: TimetableData, baseDay?: number): string {
    return JourneyFormatter.describeBodyWithBaseDay(j, data,
      baseDay === undefined ? Math.floor(j.firstDep / 1440) : baseDay);
  }

  static describeBodyWithBaseDay(j: Journey, data: TimetableData, baseDay: number): string {
    const view = buildJourneyView(j, data, { baseDay });
    return journeyViewText(view);
  }
}
