import type { TimetableData } from './timetable';
import type { PlanProfile, Planner } from './planner';
import type { PerfProfile } from './types';
import { Journey, MultiOptions, SearchOptions, SplitOptions } from './types';
import { formatHm } from './text';
import {
  buildJourneyView,
  journeyViewText,
  type JourneyTightTransfer,
  type JourneyView,
} from './journeyView';

/** 搜索模式选项映射、紧凑换乘补算与结果文本组装（对应 MainForm.SearchModes）。 */
export class SearchModes {
  private minTransferRef: number = 15;
  private slackUsed: number = 0;
  tightSigs: Set<string> = new Set<string>();
  tightGap: Map<string, number> = new Map<string, number>();

  resetTight(): void {
    this.tightSigs.clear();
    this.tightGap.clear();
  }

  static tightMinutes(opt: SearchOptions, slack: number): number {
    const s = Math.max(0, slack || 0);
    return Math.max(1, opt.minTransferMinutes - s);
  }

  static buildMultiOptions(opt: SearchOptions, profile: PerfProfile, slack: number = 0): MultiOptions {
    const mo = new MultiOptions();
    mo.maxTransfers = Math.max(0, opt.maxTransfers);
    // 换乘次数下限跟随用户设置：原来写死 3，导致"最多中转 1/2 次 + 多换乘模式"必然 0 条。
    mo.minTransfers = Math.min(3, mo.maxTransfers);
    mo.minTransferMinutes = SearchModes.tightMinutes(opt, slack);
    mo.allowOvernightTransfer = opt.allowOvernightTransfer;
    mo.maxTotalMinutes = opt.allowOvernightTransfer ? 48 * 60 : 24 * 60;
    mo.maxWaitMinutes = opt.allowOvernightTransfer ? 12 * 60 : 240;
    mo.topK = Math.max(1, opt.topK);
    mo.departEarliest = opt.departEarliest;
    mo.departLatest = opt.departLatest;
    mo.maxArrivalDays = opt.maxArrivalDays;
    mo.arriveEarliest = opt.arriveEarliest;
    mo.arriveLatest = opt.arriveLatest;
    mo.arriveSameDay = opt.arriveSameDay;
    mo.arriveNextDay = opt.arriveNextDay;
    mo.allowSameCityTransfer = opt.allowSameCityTransfer;
    mo.includeSameCityAtStart = opt.includeSameCityAtStart;
    mo.includeSameCityAtDestination = opt.includeSameCityAtDestination;
    mo.restrictTransfers = opt.restrictTransfers;
    opt.transferStations.forEach((id) => mo.transferStations.add(id));
    for (let i = 0; i < opt.mustPassStations.length; i++) mo.mustPassStations.push(opt.mustPassStations[i]);
    mo.bedRules = opt.bedRules;
    mo.excludeNoHardSeat = opt.excludeNoHardSeat;
    mo.excludeAllSoftSleeper = opt.excludeAllSoftSleeper;
    mo.beamWidth = Math.max(1, profile.beamWidth);
    mo.maxExpandedStates = Math.max(0, profile.multiStateBudget);
    mo.searchSeconds = Math.max(5, profile.searchSeconds);
    opt.allowedTypes.forEach((c) => mo.allowedTypes.add(c));
    for (let i = 0; i < opt.banned.length; i++) mo.banned.push(opt.banned[i]);
    opt.bannedSchedules.forEach((key) => mo.bannedSchedules.add(key));
    return mo;
  }

  static buildSplitOptions(opt: SearchOptions, profile: PerfProfile, slack: number = 0): SplitOptions {
    const so = new SplitOptions();
    so.lateMinutes = 120;
    so.baseCount = 3;
    so.replacePerLeg = 6;
    so.topK = Math.max(1, opt.topK);
    so.maxTransfers = Math.max(0, opt.maxTransfers);
    so.subMaxTransfers = Math.max(0, opt.maxTransfers);
    so.minTransferMinutes = SearchModes.tightMinutes(opt, slack);
    so.departEarliest = opt.departEarliest;
    so.departLatest = opt.departLatest;
    so.maxArrivalDays = opt.maxArrivalDays;
    so.restrictTransfers = opt.restrictTransfers;
    opt.transferStations.forEach((id) => so.transferStations.add(id));
    for (let i = 0; i < opt.mustPassStations.length; i++) so.mustPassStations.push(opt.mustPassStations[i]);
    so.bedRules = opt.bedRules;
    so.excludeNoHardSeat = opt.excludeNoHardSeat;
    so.excludeAllSoftSleeper = opt.excludeAllSoftSleeper;
    so.includeSameCityAtDestination = opt.includeSameCityAtDestination;
    opt.allowedTypes.forEach((c) => so.allowedTypes.add(c));
    for (let i = 0; i < opt.banned.length; i++) so.banned.push(opt.banned[i]);
    opt.bannedSchedules.forEach((key) => so.bannedSchedules.add(key));
    // 注意：PerfProfile 只影响多换乘的束宽/时间预算，不改动拆段等算法参数
    void profile;
    return so;
  }

  /** 用更短的最小换乘再算一遍，把多出来的紧凑方案并入 main。 */
  mergeTight(
    main: Journey[],
    opt: SearchOptions,
    fromId: number,
    toId: number,
    planner: Planner,
    slack: number,
    profile: PlanProfile,
  ): boolean {
    const tightMin = SearchModes.tightMinutes(opt, slack);
    this.minTransferRef = opt.minTransferMinutes;
    this.slackUsed = slack;
    this.tightSigs.clear();
    this.tightGap.clear();
    if (tightMin >= opt.minTransferMinutes) return false;

    const alt = new SearchOptions();
    alt.maxTransfers = opt.maxTransfers;
    alt.minTransferMinutes = tightMin;
    alt.departEarliest = opt.departEarliest;
    alt.departLatest = opt.departLatest;
    alt.arriveEarliest = opt.arriveEarliest;
    alt.arriveLatest = opt.arriveLatest;
    alt.maxArrivalDays = opt.maxArrivalDays;
    alt.topK = Math.max(opt.topK * 2, opt.topK + 8);
    alt.includeSameCityAtStart = opt.includeSameCityAtStart;
    alt.anyTime = opt.anyTime;
    alt.restrictTransfers = opt.restrictTransfers;
    alt.allowSameCityTransfer = opt.allowSameCityTransfer;
    alt.bedRules = opt.bedRules;
    alt.excludeNoHardSeat = opt.excludeNoHardSeat;
    alt.excludeAllSoftSleeper = opt.excludeAllSoftSleeper;
    opt.allowedTypes.forEach((c) => alt.allowedTypes.add(c));
    opt.transferStations.forEach((id) => alt.transferStations.add(id));
    for (let i = 0; i < opt.mustPassStations.length; i++) alt.mustPassStations.push(opt.mustPassStations[i]);
    for (let i = 0; i < opt.banned.length; i++) alt.banned.push(opt.banned[i]);
    opt.bannedSchedules.forEach((key) => alt.bannedSchedules.add(key));

    const extra = planner.search(fromId, toId, alt, profile).journeys;
    const have = new Set<string>();
    for (let i = 0; i < main.length; i++) have.add(main[i].signature());

    let added = 0;
    for (let i = 0; i < extra.length; i++) {
      const j = extra[i];
      const sig = j.signature();
      if (have.has(sig)) continue;
      const gap = SearchModes.minTransferGap(j);
      if (gap >= opt.minTransferMinutes) continue;
      have.add(sig);
      this.tightSigs.add(sig);
      this.tightGap.set(sig, gap);
      main.push(j);
      added++;
    }
    if (added === 0) {
      this.tightSigs.clear();
      this.tightGap.clear();
      return false;
    }
    main.sort((a, b) => {
      const c = a.duration() - b.duration();
      if (c !== 0) return c;
      return a.transferCount() - b.transferCount();
    });
    if (main.length > opt.topK) main.splice(opt.topK, main.length - opt.topK);
    return true;
  }

  static minTransferGap(j: Journey): number {
    let min = Number.MAX_SAFE_INTEGER;
    for (let i = 1; i < j.legs.length; i++) {
      const gap = j.legs[i].depAbs - j.legs[i - 1].arrAbs;
      if (gap < min) min = gap;
    }
    return min === Number.MAX_SAFE_INTEGER ? 9999 : min;
  }

  tightTransfer(j: Journey): JourneyTightTransfer | null {
    const sig = j.signature();
    if (!this.tightSigs.has(sig)) return null;
    const gap = this.tightGap.get(sig);
    if (gap === undefined) return null;
    return {
      gapMinutes: gap,
      minTransferMinutes: this.minTransferRef,
      savedMinutes: Math.max(0, this.minTransferRef - gap),
    };
  }

  view(j: Journey, data: TimetableData, index: number, baseDay?: number): JourneyView {
    return buildJourneyView(j, data, {
      index,
      baseDay,
      tight: this.tightTransfer(j),
    });
  }

  /** 多换乘 / 拆段模式的结果标题与列表。 */
  formatModeResult(
    title: string, fromName: string, toName: string,
    views: JourneyView[], stats: string, opt: SearchOptions,
    serviceDate: string, staleNotice: string = '',
  ): string {
    const sb: string[] = [];
    sb.push('【' + fromName + ' → ' + toName + '】  ' + title +
      (opt.anyTime ? '  出发时间不限' : ('  出发 ' + formatHm(opt.departEarliest) + '–' + formatHm(opt.departLatest))) +
      (opt.arriveLatest < 1439 || opt.arriveSameDay || opt.arriveNextDay ? '  到达 ' + (opt.arriveNextDay ? '次日 ' : opt.arriveSameDay ? '当天 ' : '') + formatHm(opt.arriveLatest) + ' 前' : '') +
      (serviceDate ? '  数据日期 ' + serviceDate : ''));
    if (staleNotice) sb.push(staleNotice);
    if (views.length === 0) {
      sb.push('');
      sb.push('没有找到方案。可以放宽出发时间或增加中转次数。');
      return sb.join('\r\n') + '\r\n';
    }
    sb.push('共 ' + views.length + ' 条；' + stats);
    sb.push('');
    for (let i = 0; i < views.length; i++) {
      sb.push(journeyViewText(views[i], { index: true }));
      sb.push('');
    }
    return sb.join('\r\n');
  }

  /** 普通模式结果文本。 */
  formatResult(
    fromName: string, toName: string, views: JourneyView[],
    stats: string, opt: SearchOptions, modeTitle: string | null,
    serviceDate: string, softOnlyCount: number, staleNotice: string = '',
  ): string {
    const sb: string[] = [];
    sb.push('【' + fromName + ' → ' + toName + '】' +
      (modeTitle ? '  ' + modeTitle : '') +
      (opt.anyTime ? '  出发时间不限' : ('  出发 ' + formatHm(opt.departEarliest) + '–' + formatHm(opt.departLatest))) +
      '  最多中转 ' + opt.maxTransfers + ' 次' +
      '  最小换乘 ' + opt.minTransferMinutes + ' 分钟' +
      (serviceDate ? '  数据日期 ' + serviceDate : '') +
      (opt.excludeNoHardSeat ? '  已排除无硬座' : '') +
      (opt.excludeAllSoftSleeper ? '  已排除全软卧' : '') +
      (opt.arriveLatest < 1439 || opt.arriveSameDay || opt.arriveNextDay ? '  到达 ' + (opt.arriveNextDay ? '次日 ' : opt.arriveSameDay ? '当天 ' : '') + formatHm(opt.arriveLatest) + ' 前' : '') +
      (opt.transferNote ? '  中转站：' + opt.transferNote : ''));
    if (staleNotice) sb.push(staleNotice);
    if (views.some((view) => view.tight !== null)) {
      sb.push('已补算紧凑换乘方案（允许比最小换乘少等 ' +
        (this.minTransferRef - SearchModes.tightMinutes(opt, this.slackUsed)) +
        ' 分钟），带 ⚡ 的需要抓紧换乘');
    }
    const mainPane = !modeTitle;
    if (opt.excludeAllSoftSleeper && softOnlyCount === 0 && mainPane) {
      sb.push('提示：当前「全软卧」名单没有命中任何车次（默认留空）。点“编辑卧铺规则”，在“全软卧=”后面填上车次即可生效。');
    }
    if (views.length === 0) {
      sb.push('');
      sb.push('没有找到符合条件的方案。可以尝试：放宽出发时间、增加中转次数、或取消车型/屏蔽限制。');
      return sb.join('\r\n') + '\r\n';
    }
    sb.push('共 ' + views.length + ' 条方案，按全程时间从短到长排序。');
    sb.push('');
    for (let i = 0; i < views.length; i++) {
      sb.push(journeyViewText(views[i], { index: true }));
      sb.push('');
    }
    return sb.join('\r\n');
  }

}
