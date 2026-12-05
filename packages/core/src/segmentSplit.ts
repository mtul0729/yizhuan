import type { TimetableData } from './timetable';
import type { PlanProfile, Planner, SearchResult } from './planner';
import type { Leg, SequenceItem, SplitOptions } from './types';
import { isCityLeg, isLeg, Journey, SearchOptions, passJourneyConstraints } from './types';

/**
 * 拆段子搜索的候选池上限。
 *
 * 子搜索按全局时长取 topK，之后才按“不得晚于原段 + lateMinutes”过滤；
 * 单快照回退会把同一车次的后续服务日也作为候选，若 topK 只取
 * replacePerLeg 条，这些同日重复会挤掉真正可替换的换乘方案。
 * 这里取产品结果上限 200，保证过滤前有足够候选。
 */
const SPLIT_SUB_TOP_K = 200;

export interface SplitResult {
  journeys: Journey[];
  stats: string;
}

/** 拆段替换：只拆高铁/动车段，比原方案最多晚到 LateMinutes。 */
export class SegmentSplitSearch {
  private data: TimetableData;
  private planner: Planner;

  constructor(data: TimetableData, planner: Planner) {
    this.data = data;
    this.planner = planner;
  }

  search(
    fromId: number,
    toId: number,
    opt: SplitOptions,
    profile: PlanProfile,
  ): SplitResult {
    const baseOpt = new SearchOptions();
    baseOpt.maxTransfers = opt.maxTransfers;
    baseOpt.minTransferMinutes = opt.minTransferMinutes;
    baseOpt.topK = Math.max(3, opt.baseCount);
    baseOpt.departEarliest = opt.departEarliest;
    baseOpt.departLatest = opt.departLatest;
    baseOpt.maxArrivalDays = opt.maxArrivalDays;
    baseOpt.restrictTransfers = opt.restrictTransfers;
    opt.transferStations.forEach((id) => baseOpt.transferStations.add(id));
    for (let i = 0; i < opt.mustPassStations.length; i++) {
      baseOpt.mustPassStations.push(opt.mustPassStations[i]);
    }
    baseOpt.bedRules = opt.bedRules;
    baseOpt.excludeNoHardSeat = opt.excludeNoHardSeat;
    baseOpt.excludeAllSoftSleeper = opt.excludeAllSoftSleeper;
    baseOpt.allowSameCityTransfer = true;
    baseOpt.includeSameCityAtDestination = opt.includeSameCityAtDestination;
    opt.allowedTypes.forEach((c) => baseOpt.allowedTypes.add(c));
    for (let i = 0; i < opt.banned.length; i++) baseOpt.banned.push(opt.banned[i]);
    opt.bannedSchedules.forEach((key) => baseOpt.bannedSchedules.add(key));

    const baseResult = this.planner.search(fromId, toId, baseOpt, profile);
    const baseList = baseResult.journeys;
    if (baseList.length === 0) {
      return { journeys: baseList, stats: '先算最优方案时就没有结果（' + baseResult.stats + '）' };
    }

    const results: Journey[] = [];
    const seen = new Set<string>();
    for (let i = 0; i < baseList.length && i < opt.baseCount; i++) {
      if (seen.has(baseList[i].signature())) continue;
      seen.add(baseList[i].signature());
      results.push(baseList[i]);
    }

    let replaced = 0;
    const baseCount = Math.min(opt.baseCount, baseList.length);
    for (let bi = 0; bi < baseCount; bi++) {
      const baseJourney = baseList[bi];
      for (let li = 0; li < baseJourney.legs.length; li++) {
        const leg = baseJourney.legs[li];
        if (leg.arrAbs - leg.depAbs < 30) continue;
        const t = this.data.trains[leg.trainId];
        if (!SegmentSplitSearch.isHighSpeed(t.typeChar)) continue;

        const sub = new SearchOptions();
        sub.maxTransfers = Math.max(0, opt.subMaxTransfers);
        sub.minTransferMinutes = opt.minTransferMinutes;
        sub.topK = Math.max(SPLIT_SUB_TOP_K, opt.replacePerLeg);
        sub.startMinutes = leg.depAbs;
        sub.departEarliest = 0;
        sub.departLatest = 1439;
        sub.arriveEarliest = 0;
        sub.arriveLatest = 1439;
        sub.maxArrivalDays = opt.maxArrivalDays;
        sub.restrictTransfers = opt.restrictTransfers;
        opt.transferStations.forEach((id) => sub.transferStations.add(id));
        sub.bedRules = opt.bedRules;
        sub.excludeNoHardSeat = opt.excludeNoHardSeat;
        sub.excludeAllSoftSleeper = opt.excludeAllSoftSleeper;
        sub.allowSameCityTransfer = true;
        opt.allowedTypes.forEach((c) => sub.allowedTypes.add(c));
        for (let i = 0; i < opt.banned.length; i++) sub.banned.push(opt.banned[i]);
        opt.bannedSchedules.forEach((key) => sub.bannedSchedules.add(key));

        const subResult: SearchResult = this.planner.search(
          leg.fromStation, leg.toStation, sub, profile,
        );
        let take = 0;
        for (let si = 0; si < subResult.journeys.length && take < opt.replacePerLeg; si++) {
          const s = subResult.journeys[si];
          if (s.legs.length < 2) continue;
          if (s.arrival > leg.arrAbs + opt.lateMinutes) continue;
          if (s.firstDep < leg.depAbs) continue;
          const merged = this.splice(baseJourney, leg, s);
          if (!merged) continue;
          if (merged.duration() > baseJourney.duration() + opt.lateMinutes) continue;
          if (!passJourneyConstraints(merged, opt)) continue;
          if (seen.has(merged.signature())) continue;
          seen.add(merged.signature());
          results.push(merged);
          replaced++;
          take++;
        }
      }
    }

    results.sort((a, b) => {
      const c = a.duration() - b.duration();
      if (c !== 0) return c;
      return b.transferCount() - a.transferCount();
    });
    if (results.length > opt.topK) results.splice(opt.topK, results.length - opt.topK);
    return {
      journeys: results,
      stats: '基础方案 ' + baseCount + ' 条，' + baseResult.stats + '；拆段替换 ' + replaced + ' 条',
    };
  }

  private splice(baseJourney: Journey, target: Leg, replacement: Journey): Journey | null {
    const idx = baseJourney.sequence.indexOf(target);
    if (idx < 0) return null;

    const j = new Journey();
    for (let i = 0; i < idx; i++) SegmentSplitSearch.addItem(j, baseJourney.sequence[i] as SequenceItem);
    for (let i = 0; i < replacement.sequence.length; i++) SegmentSplitSearch.addItem(j, replacement.sequence[i] as SequenceItem);
    for (let i = idx + 1; i < baseJourney.sequence.length; i++) SegmentSplitSearch.addItem(j, baseJourney.sequence[i] as SequenceItem);
    if (j.sequence.length === 0) return null;

    let first = -1;
    let last = -1;
    for (let i = 0; i < j.sequence.length; i++) {
      const item: SequenceItem = j.sequence[i];
      if (isLeg(item)) {
        if (first < 0) first = item.depAbs;
        last = item.arrAbs;
      } else if (isCityLeg(item)) {
        last = item.endAbs;
      }
    }
    if (first < 0) return null;
    j.firstDep = first;
    j.arrival = last;
    let hs = 0;
    for (let i = 0; i < j.legs.length; i++) {
      if (SegmentSplitSearch.isHighSpeed(this.data.trains[j.legs[i].trainId].typeChar)) hs++;
    }
    j.highSpeedLegs = hs;
    return j;
  }

  private static addItem(j: Journey, item: SequenceItem): void {
    if (isLeg(item)) {
      j.legs.push(item);
      j.sequence.push(item);
    } else if (isCityLeg(item)) {
      j.cityLegs.push(item);
      j.sequence.push(item);
    }
  }

  static isHighSpeed(t: string): boolean {
    return t === 'X' || t === 'G' || t === 'D' || t === 'C' || t === 'S';
  }
}
