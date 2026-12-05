import type { PlatformBridge } from './bridge';
import { ServiceCalendar } from './serviceCalendar';
import { LuLuTongUpdater } from './luLuTong';
import { EmptyTimetableError, TimetableLoader, type TimetableData } from './timetable';
import { Planner } from './planner';
import type { PlannerCacheStats } from './planner';
import type { PlannerResultCache } from './plannerCache';
import type { PlannerFrontierCache } from './plannerFrontier';
import { MultiTransferSearch } from './multiTransfer';
import { SegmentSplitSearch } from './segmentSplit';
import { SearchModes } from './searchModes';
import { SeatRules } from './seatRules';
import { ManualStopStore } from './manualStops';
import { resolveStationId } from './searchRequest';
import { HubRecommender, type HubRecommendOptions } from './hubRecommend';
import type {
  HubRecommendation, Journey, ManualStop, PerfProfile, SearchOutcome, UpdateOutcome,
} from './types';
import { SearchOptions } from './types';
import {
  hasArrivalLimit, passArrivalLimit, passDepartureLimit, passJourneyConstraints,
} from './types';
import { formatDuration } from './text';
import { isoDate } from './text';
import { daysBetweenIso } from './datedSnapshots';
import type { SnapshotSource, SnapshotWriter } from './snapshotSource';
import type { ServiceStatusStore } from './serviceStatus';

export type SearchMode = 'normal' | 'multi' | 'split';

export interface SearchExtras {
  mode?: SearchMode;
  /** 紧凑换乘"可少等"分钟数。 */
  slack?: number;
  /** 乘车日期；传入时按该日期加载窗口快照，并在可联网时核验停运。 */
  travelDate?: Date;
  /** 是否联网核验；默认 true，显式 false 时只查离线数据。 */
  verifyOnline?: boolean;
  /** 是否把"辽阳站/辽阳火车站"自动归一为"辽阳"。 */
  normalizeStation?: boolean;
}

/** 三端唯一搜索会话：独占时刻表、规划器、手动补站与派生查找。 */
export class SearchEngine {
  private bridge: PlatformBridge | null = null;
  private dataDir: string = '';
  private loadPlatforms: boolean = true;
  private snapshotSource: SnapshotSource | null = null;
  private snapshotWriter: SnapshotWriter | null = null;
  private serviceStatusStore: ServiceStatusStore | null = null;
  private data: TimetableData | null = null;
  private planner: Planner | null = null;
  private plannerCache: PlannerResultCache | null = null;
  private plannerFrontierCache: PlannerFrontierCache | null = null;
  private manualStops: ManualStop[] = [];
  private seatRules: SeatRules | null = null;
  private seatRulesFingerprint: string | null = null;
  /** 只保留最近一次日期窗口，避免多份全量快照长期占用内存。 */
  private windowKey: string = '';
  private windowData: TimetableData | null = null;
  private windowPlanner: Planner | null = null;

  async init(
    bridge: PlatformBridge,
    dataDir: string,
    options: {
      platforms?: boolean;
      snapshotSource?: SnapshotSource;
      snapshotWriter?: SnapshotWriter;
      serviceStatusStore?: ServiceStatusStore;
      plannerCache?: PlannerResultCache;
      plannerFrontierCache?: PlannerFrontierCache;
    } = {},
  ): Promise<void> {
    this.bridge = bridge;
    this.dataDir = dataDir;
    this.loadPlatforms = options.platforms !== false;
    this.snapshotSource = options.snapshotSource || null;
    this.snapshotWriter = options.snapshotWriter || null;
    this.serviceStatusStore = options.serviceStatusStore || null;
    this.plannerCache = options.plannerCache || null;
    this.plannerFrontierCache = options.plannerFrontierCache || null;
    await this.reload();
  }

  async reload(): Promise<void> {
    if (!this.bridge) throw new Error('SearchEngine 尚未 init');
    this.manualStops = await ManualStopStore.load(this.bridge, this.dataDir);
    try {
      this.data = await TimetableLoader.loadAll(this.bridge, this.dataDir, {
        platforms: this.loadPlatforms,
        manualStops: this.manualStops,
      });
    } catch (error) {
      if (!(error instanceof EmptyTimetableError)) throw error;
      const seeded = this.snapshotSource
        ? await TimetableLoader.loadSeedFromSource(
            this.snapshotSource,
            this.bridge,
            this.dataDir,
            {
              platforms: this.loadPlatforms,
              manualStops: this.manualStops,
            },
          )
        : null;
      if (!seeded) throw error;
      seeded.warnings.push(
        '主时刻表为空，已用 ' + (seeded.asOfDate || seeded.serviceDate || '最近') +
        ' 的日期快照建立基础数据。',
      );
      this.data = seeded;
    }
    this.planner = new Planner(this.data, {
      cache: this.plannerCache || undefined,
      frontierCache: this.plannerFrontierCache || undefined,
    });
    // 数据重新载入后车次列表可能变化，强制下次搜索重算软卧统计。
    this.seatRulesFingerprint = null;
    this.windowKey = '';
    this.windowData = null;
    this.windowPlanner = null;
    this.seatRules = await SeatRules.load(this.bridge, this.dataDir);
  }

  /** 按乘车日期加载窗口快照；没有快照源或读取失败时返回 null，由调用方回退单份快照。 */
  private async loadWindowData(
    travelDate: string,
    maxArrivalDays: number,
  ): Promise<{ data: TimetableData; planner: Planner } | null> {
    if (!this.bridge || !this.data || !this.snapshotSource) return null;
    const days = Math.max(0, Math.floor(maxArrivalDays));
    const key = travelDate + '|' + days;
    if (this.windowKey === key && this.windowData && this.windowPlanner) {
      return { data: this.windowData, planner: this.windowPlanner };
    }
    let loaded: TimetableData | null = null;
    try {
      loaded = await TimetableLoader.loadWindow(this.bridge, this.dataDir, {
        travelDate,
        maxArrivalDays: days,
        snapshotSource: this.snapshotSource,
        platforms: this.loadPlatforms,
        manualStops: this.manualStops,
        seed: this.data,
      });
    } catch (_error) {
      loaded = null;
    }
    if (!loaded) return null;
    this.windowKey = key;
    this.windowData = loaded;
    this.windowPlanner = new Planner(loaded, {
      cache: this.plannerCache || undefined,
      frontierCache: this.plannerFrontierCache || undefined,
    });
    return { data: this.windowData, planner: this.windowPlanner };
  }

  /** 快照同步写入后丢弃日期窗口缓存，让下一次查询重新读取。 */
  invalidateSnapshotWindow(): void {
    this.windowKey = '';
    this.windowData = null;
    this.windowPlanner = null;
  }

  /** 站名容错：完整名 → 去"火车站/车站/站"后缀。 */
  resolveStation(name: string): number {
    if (!this.data) return -1;
    return resolveStationId(this.data, name);
  }

  /** 已加载的时刻表数据；只读用途（CLI 输出站名/站台、统计信息）。 */
  getData(): TimetableData {
    if (!this.data) throw new Error('SearchEngine 尚未 init');
    return this.data;
  }

  /** 按乘车日期读取窗口快照；没有快照源时回退基础数据。 */
  async dataForDate(travelDate: string, maxArrivalDays = 1): Promise<TimetableData> {
    if (!this.data) throw new Error('SearchEngine 尚未 init');
    const windowed = await this.loadWindowData(travelDate, maxArrivalDays);
    return windowed ? windowed.data : this.data;
  }

  /** 当前规划缓存计数；只在诊断或测试中读取。 */
  cacheStats(): { base: PlannerCacheStats | null; windowPlanner: PlannerCacheStats | null } {
    return {
      base: this.planner ? this.planner.cacheStats() : null,
      windowPlanner: this.windowPlanner ? this.windowPlanner.cacheStats() : null,
    };
  }

  getStationNames(): string[] {
    return this.getData().stations.map((station) => station.name);
  }

  /** 无解时的中转枢纽推荐：两端各取直达车，按两段车程之和排序。 */
  recommendHubs(
    from: string, to: string, options: HubRecommendOptions = {},
  ): HubRecommendation[] {
    const fromId = this.resolveStation(from);
    const toId = this.resolveStation(to);
    if (fromId < 0 || toId < 0 || fromId === toId) return [];
    return new HubRecommender(this.getData()).recommend(fromId, toId, options);
  }

  getManualStops(): ManualStop[] {
    return this.manualStops.map((stop) => ({ ...stop }));
  }

  async saveManualStops(stops: ManualStop[]): Promise<number> {
    if (!this.bridge) throw new Error('SearchEngine 尚未 init');
    await ManualStopStore.save(this.bridge, this.dataDir, stops);
    await this.reload();
    return this.manualStops.length;
  }

  async search(from: string, to: string, callerOpt: SearchOptions, profile: PerfProfile, extras: SearchExtras = {}): Promise<SearchOutcome> {
    if (!this.data || !this.planner || !this.bridge) throw new Error('SearchEngine 尚未 init');
    const baseData = this.data;
    const basePlanner = this.planner;
    const bridge = this.bridge;
    // 调用方选项只读：卧铺规则、停运车次等查询期写入都落在副本上。
    const opt = cloneSearchOptions(callerOpt);
    // 紧凑换乘标记是本次查询的产物，不放进会话级对象，避免并发查询互相清除。
    const modes = new SearchModes();
    const fromId = this.resolveStation(from);
    const toId = this.resolveStation(to);
    const mode: SearchMode = extras.mode || 'normal';
    const slack = Math.max(0, extras.slack || 0);
    const travelIso = extras.travelDate && !Number.isNaN(extras.travelDate.getTime())
      ? isoDate(extras.travelDate)
      : '';
    const staleNoticeFor = (asOf: string): string => {
      if (!travelIso || asOf === travelIso) return '';
      if (!asOf) {
        return '当前没有 ' + travelIso + ' 的时刻表，使用内置离线数据，车次可能已停运或时刻已调整。';
      }
      return '当前没有 ' + travelIso + ' 的时刻表，使用 ' + asOf +
        ' 快照，车次可能已停运或时刻已调整。';
    };

    const empty = (notice: string): SearchOutcome => {
      const asOf = baseData.asOfDate || baseData.serviceDate;
      return {
        journeys: [], views: [],
        stats: '', text: '', networkNotice: notice, modeTitle: modeTitle(mode), truncated: false,
        dataAsOf: asOf, travelDate: travelIso, staleNotice: staleNoticeFor(asOf),
      };
    };
    if (fromId < 0) return empty('没有找到出发站“' + from + '”。');
    if (toId < 0) return empty('没有找到目的站“' + to + '”。');
    if (fromId === toId) return empty('出发站与目的站相同。');

    // 卧铺规则：读一次文件文本做指纹，未变则复用缓存解析结果。
    // 软卧统计随日期窗口的车次列表变化，每次搜索都要按当前数据重算。
    const rulesPath = SeatRules.filePath(this.dataDir);
    let rulesText: string | null = null;
    try {
      if (await bridge.exists(rulesPath)) rulesText = await bridge.readText(rulesPath);
    } catch (_error) {
      rulesText = null;
    }
    const fingerprint = rulesText === null ? '' : rulesText;
    if (fingerprint !== this.seatRulesFingerprint || !this.seatRules) {
      this.seatRules = rulesText === null
        ? await SeatRules.load(bridge, this.dataDir)
        : await SeatRules.load(bridge, this.dataDir, rulesText);
      this.seatRulesFingerprint = fingerprint;
    }
    opt.bedRules = this.seatRules;

    // 有乘车日时优先加载该日期的窗口快照；失败或没有索引则回退单份快照。
    let data: TimetableData = baseData;
    let planner: Planner = basePlanner;
    if (travelIso) {
      const windowed = await this.loadWindowData(travelIso, opt.maxArrivalDays);
      if (windowed) {
        data = windowed.data;
        planner = windowed.planner;
      }
    }
    const dataAsOf = data.asOfDate || data.serviceDate;
    const staleNotice = staleNoticeFor(dataAsOf);
    let softOnlyCount = 0;
    for (let i = 0; i < data.trains.length; i++) {
      if (this.seatRules.isSoftOnly(data.trains[i].code)) softOnlyCount++;
    }

    const networkEnabled = !!extras.travelDate && bridge.capabilities.canNetwork &&
      extras.verifyOnline !== false;
    // 路路通停运写入快照正文（@cancelled），这里按服务日还原成 tombstone。
    // 离线查询直接屏蔽；联网查询保留候选，只有 12306 明确 Running 才恢复。
    const cancelledOnDate = new Map<string, Set<string>>();
    const cancelledWithoutDate = new Set<string>();
    for (let i = 0; i < data.trains.length; i++) {
      const train = data.trains[i];
      if (!train.cancelled) continue;
      const code = ServiceCalendar.baseCode(train.code);
      if (!code) continue;
      if (!train.serviceDate) {
        cancelledWithoutDate.add(code);
        continue;
      }
      let codes = cancelledOnDate.get(train.serviceDate);
      if (!codes) {
        codes = new Set<string>();
        cancelledOnDate.set(train.serviceDate, codes);
      }
      codes.add(code);
    }
    const isCancelledCode = (code: string, serviceDate: string): boolean => {
      const base = ServiceCalendar.baseCode(code);
      if (!base) return false;
      if (serviceDate) return cancelledOnDate.get(serviceDate)?.has(base) === true;
      return cancelledWithoutDate.has(base);
    };
    if (!networkEnabled) {
      cancelledOnDate.forEach((codes, serviceDate) => {
        codes.forEach((code) => {
          const key = ServiceCalendar.scheduleKey(code, serviceDate);
          if (key) opt.bannedSchedules.add(key);
        });
      });
      cancelledWithoutDate.forEach((code) => opt.banned.push(code));
    }
    const stoppedSchedules = new Set<string>();
    let journeys: Journey[] = [];
    let stats = '';
    let truncated = false;
    let onlineChecks = 0;

    for (let attempt = 0; attempt < (networkEnabled ? 16 : 1); attempt++) {
      if (mode === 'multi') {
        const mo = SearchModes.buildMultiOptions(opt, profile, slack);
        const result = new MultiTransferSearch(data).search(fromId, toId, mo);
        journeys = result.journeys;
        stats = result.stats;
        truncated = result.truncated;
      } else if (mode === 'split') {
        const so = SearchModes.buildSplitOptions(opt, profile, slack);
        const result = new SegmentSplitSearch(data, planner).search(fromId, toId, so, profile);
        journeys = result.journeys;
        stats = result.stats;
        truncated = false;
      } else {
        const result = planner.search(fromId, toId, opt, profile);
        journeys = result.journeys.slice();
        stats = result.stats;
        truncated = false;
        if (mode === 'normal' && slack > 0 && opt.minTransferMinutes >= 6) {
          modes.mergeTight(journeys, opt, fromId, toId, planner, slack, profile);
        }
      }
      if (journeys.length === 0 || !networkEnabled || !extras.travelDate) break;

      const found = new Set<string>();
      const byDay = SearchEngine.collectJourneyCodesByDay(
        journeys, data.windowed ? travelIso : '',
      );
      for (const [dayOffset, codes] of byDay) {
        const date = new Date(extras.travelDate.getTime());
        date.setDate(date.getDate() + dayOffset);
        const serviceDate = isoDate(date);
        const normal: string[] = [];
        const cancelled: string[] = [];
        for (let i = 0; i < codes.length; i++) {
          if (isCancelledCode(codes[i], serviceDate)) cancelled.push(codes[i]);
          else normal.push(codes[i]);
        }
        if (normal.length === 0 && cancelled.length === 0) continue;
        const stoppedOnDay = await ServiceCalendar.findStopped(normal, date, bridge, {
          store: this.serviceStatusStore || undefined,
          onNetworkCheck: () => { onlineChecks++; },
        });
        stoppedOnDay.forEach((code) => {
          const key = ServiceCalendar.scheduleKey(code, serviceDate);
          if (key) found.add(key);
        });
        if (cancelled.length > 0) {
          const notRunning = await ServiceCalendar.findNotRunning(cancelled, date, bridge, {
            store: this.serviceStatusStore || undefined,
            onNetworkCheck: () => { onlineChecks++; },
          });
          notRunning.forEach((code) => {
            const key = ServiceCalendar.scheduleKey(code, serviceDate);
            if (key) found.add(key);
          });
        }
      }
      let newlyFound = false;
      found.forEach((key) => {
        if (stoppedSchedules.has(key)) return;
        stoppedSchedules.add(key);
        opt.bannedSchedules.add(key);
        newlyFound = true;
      });
      if (!newlyFound || stoppedSchedules.size > 120) break;
    }

    if (stoppedSchedules.size > 0) {
      // 只在本次真的联网核验过时提示；已持久化的结果不再每次搜索重复刷存在感。
      if (onlineChecks > 0) {
        stats += '，已按 12306 开行日历剔除停运/未确认车 ' + stoppedSchedules.size + ' 趟';
      }
      journeys = SearchEngine.filterStopped(journeys, stoppedSchedules);
    }

    // 换乘次数上限：三种模式统一在这里兜底，防止拆段替换后超过用户设定。
    journeys = journeys.filter((j) => j.transferCount() <= opt.maxTransfers);

    // 出发时间窗：三种模式统一在这里过滤，避免 multi/split 绕过 planner 的时间筛选。
    const withinDeparture = (j: Journey): boolean => passDepartureLimit(j, opt);
    journeys = journeys.filter(withinDeparture);

    // 到达时间上限：三种模式统一在这里过滤，避免 multi/split 绕过 planner 的时间筛选。
    // 语义与 planner.passFilter 共用 passArrivalLimit：
    // 未勾次日→到达钟点在 [最早,最晚] 且 offset≤1；勾次日→必须次日（offset===1）且钟点在上限内。
    if (hasArrivalLimit(opt)) {
      const withinArrival = (j: Journey): boolean => passArrivalLimit(j, opt);
      journeys = journeys.filter(withinArrival);
    }

    // 必经站、限定换乘站、卧铺规则、到达日上限：三种模式统一出口兜底。
    // 普通模式在 Planner 内已做；多换乘 / 拆段在搜索内做一次，这里再防替换后越界。
    const withinJourneyConstraints = (j: Journey): boolean => passJourneyConstraints(j, opt);
    journeys = journeys.filter(withinJourneyConstraints);

    const fromName = data.stations[fromId].name;
    const toName = data.stations[toId].name;
    const dateText = dataAsOf;
    const baseDay = data.windowed ? 0 : undefined;
    const views = journeys.map((journey, index) => modes.view(journey, data, index + 1, baseDay));
    let text = '';
    if (mode !== 'normal') {
      text = modes.formatModeResult(
        modeTitle(mode), fromName, toName, views, stats, opt, dateText, staleNotice,
      );
    } else {
      text = modes.formatResult(
        fromName, toName, views, stats, opt, null, dateText, softOnlyCount, staleNotice,
      );
    }

    let hubs: HubRecommendation[] | undefined;
    if (journeys.length === 0) {
      hubs = new HubRecommender(data).recommend(fromId, toId, {
        allowedTypes: opt.allowedTypes,
        banned: opt.banned,
        includeSameCityAtOrigin: opt.includeSameCityAtStart,
      });
      if (hubs.length === 0) hubs = undefined;
    }

    return {
      journeys,
      views,
      stats,
      text,
      networkNotice: networkEnabled
        ? ''
        : (bridge.capabilities.canNetwork && extras.travelDate
          ? '当前未做 12306 停运核验，结果基于离线数据'
          : '当前环境未联网核验，结果基于内置数据'),
      modeTitle: modeTitle(mode),
      truncated,
      hubs,
      dataAsOf,
      travelDate: travelIso,
      staleNotice,
    };
  }

  /** 一键更新；成功后自动重载内存数据。 */
  async updateData(
    serviceDate: Date,
    includeTemp: boolean,
    addStations: boolean,
    log: (s: string) => void = () => undefined,
  ): Promise<UpdateOutcome> {
    if (!this.bridge) throw new Error('SearchEngine 尚未 init');
    const cacheRoot = joinCacheRoot(this.dataDir);
    const updater = new LuLuTongUpdater(
      this.bridge,
      this.dataDir,
      cacheRoot,
      log,
      {
        writer: this.snapshotWriter || undefined,
        source: this.snapshotSource || undefined,
        statusWriter: this.serviceStatusStore || undefined,
      },
    );
    const outcome = await updater.update(serviceDate, includeTemp, addStations, log);
    if (outcome.success) await this.reload();
    return outcome;
  }

  /**
   * 结果中涉及的车次按乘车日偏移分组，跨天用实际日期核验。
   * 传入 `axisDate` 时优先用每段自己的 `serviceDate` 计算偏移，
   * 这样窗口模式下从前一天开出的过夜车会按始发日核验。
   */
  static collectJourneyCodesByDay(journeys: Journey[], axisDate: string = ''): Map<number, string[]> {
    const byDay = new Map<number, Set<string>>();
    for (let i = 0; i < journeys.length; i++) {
      const j = journeys[i];
      for (let k = 0; k < j.legs.length; k++) {
        const leg = j.legs[k];
        const code = ServiceCalendar.baseCode(leg.code);
        if (!code) continue;
        const day = axisDate && leg.serviceDate
          ? daysBetweenIso(axisDate, leg.serviceDate)
          : Math.floor(leg.depAbs / 1440);
        let set = byDay.get(day);
        if (!set) {
          set = new Set<string>();
          byDay.set(day, set);
        }
        set.add(code);
      }
    }
    const out = new Map<number, string[]>();
    byDay.forEach((set, day) => out.set(day, Array.from(set)));
    return out;
  }

  static collectJourneyCodes(journeys: Journey[]): string[] {
    const byDay = new Map<number, Set<string>>();
    for (let i = 0; i < journeys.length; i++) {
      const j = journeys[i];
      for (let k = 0; k < j.legs.length; k++) {
        const leg = j.legs[k];
        const code = ServiceCalendar.baseCode(leg.code);
        if (!code) continue;
        const day = Math.floor(leg.depAbs / 1440);
        let set = byDay.get(day);
        if (!set) {
          set = new Set<string>();
          byDay.set(day, set);
        }
        set.add(code);
      }
    }
    const out: string[] = [];
    byDay.forEach((set) => set.forEach((code) => out.push(code)));
    return out;
  }

  static filterStopped(journeys: Journey[], stoppedSchedules: Set<string>): Journey[] {
    const result: Journey[] = [];
    for (let i = 0; i < journeys.length; i++) {
      let bad = false;
      for (let k = 0; k < journeys[i].legs.length; k++) {
        const leg = journeys[i].legs[k];
        const scheduleKey = ServiceCalendar.scheduleKey(leg.code, leg.serviceDate);
        const baseCode = ServiceCalendar.baseCode(leg.code);
        if ((scheduleKey && stoppedSchedules.has(scheduleKey)) ||
            (baseCode && stoppedSchedules.has(baseCode))) {
          bad = true;
          break;
        }
      }
      if (!bad) result.push(journeys[i]);
    }
    return result;
  }
}

/** 复制查询选项，隔断调用方与搜索过程之间的共享可变状态。 */
function cloneSearchOptions(source: SearchOptions): SearchOptions {
  const copy = Object.assign(new SearchOptions(), source);
  copy.allowedTypes = new Set(source.allowedTypes);
  copy.banned = source.banned.slice();
  copy.bannedSchedules = new Set(source.bannedSchedules);
  copy.transferStations = new Set(source.transferStations);
  copy.mustPassStations = source.mustPassStations.slice();
  copy.highSpeedTypes = new Set(source.highSpeedTypes);
  return copy;
}

function modeTitle(mode: SearchMode): string {
  if (mode === 'multi') return '多换乘（换乘次数优先，可绕远）';
  if (mode === 'split') return '拆段替换（先算最快，再把高铁段拆成多段）';
  return '普通（最快）';
}

function joinCacheRoot(dataDir: string): string {
  const normalized = dataDir.replace(/\\/g, '/').replace(/\/+$/, '');
  const idx = normalized.lastIndexOf('/数据');
  if (idx > 0) return normalized.slice(0, idx) + '/数据缓存';
  return normalized.replace(/\/base$/, '') + '/数据缓存';
}

export { SearchModes, formatDuration };
