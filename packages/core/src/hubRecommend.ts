/**
 * 无解时的中转枢纽推荐。
 *
 * 不做完整路径搜索：只统计「出发端 → 枢纽」与「枢纽 → 目的端」各自的直达车，
 * 取两端可达站的交集，按两段最快车程之和排序。计算量是一次全表扫描，
 * 适合在普通搜索已经无解后作为兜底提示。
 */
import type { TimetableData } from './timetable';
import { Planner } from './planner';
import type { BanRule, HubRecommendation } from './types';
import { formatDuration } from './text';

export const HUB_RECOMMEND_LIMIT = 40;

export interface HubRecommendOptions {
  /** 空集合表示不限车型。 */
  allowedTypes?: Set<string>;
  /** 与普通搜索一致的屏蔽规则。 */
  banned?: string[];
  /** 出发站是否包含同城站，对应 SearchOptions.includeSameCityAtStart。 */
  includeSameCityAtOrigin?: boolean;
  /** 目的站是否包含同城站，默认包含。 */
  includeSameCityAtDestination?: boolean;
  limit?: number;
}

interface LegStat {
  minutes: number;
  trains: number;
}

export class HubRecommender {
  constructor(private readonly data: TimetableData) {}

  recommend(
    fromId: number,
    toId: number,
    options: HubRecommendOptions = {},
  ): HubRecommendation[] {
    if (fromId < 0 || toId < 0 || fromId === toId) return [];
    const allowed = options.allowedTypes || new Set<string>();
    const bans: BanRule[] = Planner.parseBans(options.banned || []);
    const fromFamily = this.stationOffsets(fromId, true);
    const toFamily = this.stationOffsets(toId, true);

    const prev = this.collect(
      this.stationOffsets(fromId, options.includeSameCityAtOrigin === true),
      allowed,
      bans,
      true,
    );
    const next = this.collect(
      this.stationOffsets(toId, options.includeSameCityAtDestination !== false),
      allowed,
      bans,
      false,
    );

    const hubs: HubRecommendation[] = [];
    prev.forEach((before, stationId) => {
      const after = next.get(stationId);
      if (!after) return;
      if (stationId === fromId || stationId === toId) return;
      if (fromFamily.has(stationId) || toFamily.has(stationId)) return;
      const station = this.data.stations[stationId];
      if (!station) return;
      hubs.push({
        stationId,
        station: station.name,
        prevMinutes: before.minutes,
        prevTrains: before.trains,
        nextMinutes: after.minutes,
        nextTrains: after.trains,
        totalMinutes: before.minutes + after.minutes,
      });
    });

    hubs.sort((a, b) => {
      const byTime = a.totalMinutes - b.totalMinutes;
      if (byTime !== 0) return byTime;
      const byTrains = (b.prevTrains + b.nextTrains) - (a.prevTrains + a.nextTrains);
      if (byTrains !== 0) return byTrains;
      return a.station.localeCompare(b.station, 'zh-CN');
    });
    const limit = Math.max(1, options.limit === undefined ? HUB_RECOMMEND_LIMIT : options.limit);
    return hubs.slice(0, limit);
  }

  /** 站点自身加同城站（若启用），值为到目标站的接驳分钟数。 */
  private stationOffsets(stationId: number, includeLinks: boolean): Map<number, number> {
    const offsets = new Map<number, number>();
    offsets.set(stationId, 0);
    if (!includeLinks) return offsets;
    const station = this.data.stations[stationId];
    if (!station) return offsets;
    for (let i = 0; i < station.links.length; i++) {
      const link = station.links[i];
      const existing = offsets.get(link.to);
      if (existing === undefined || link.minutes < existing) offsets.set(link.to, link.minutes);
    }
    return offsets;
  }

  /**
   * 扫描全部车次，统计端点站到每个下游站（或每个上游站）的最快车程与车次数。
   * 同一趟车对同一枢纽只计一次，避免因中途重复停靠虚增。
   */
  private collect(
    offsets: Map<number, number>,
    allowed: Set<string>,
    bans: BanRule[],
    forward: boolean,
  ): Map<number, LegStat> {
    const stats = new Map<number, LegStat>();
    for (let ti = 0; ti < this.data.trains.length; ti++) {
      const train = this.data.trains[ti];
      if (!Planner.typeAllowed(train.typeChar, allowed)) continue;
      if (Planner.isBanned(train, bans)) continue;
      const stops = train.stopCount();
      if (stops < 2) continue;

      let edge = -1;
      let edgeOffset = 0;
      if (forward) {
        let best = Number.MAX_SAFE_INTEGER;
        for (let i = 0; i < stops; i++) {
          const offset = offsets.get(train.stopStation[i]);
          if (offset === undefined) continue;
          const ready = train.dep[i] + offset;
          if (ready < best) {
            best = ready;
            edge = i;
            edgeOffset = offset;
          }
        }
      } else {
        let best = -Number.MAX_SAFE_INTEGER;
        for (let i = 0; i < stops; i++) {
          const offset = offsets.get(train.stopStation[i]);
          if (offset === undefined) continue;
          const arrive = train.arr[i] + offset;
          if (arrive > best) {
            best = arrive;
            edge = i;
            edgeOffset = offset;
          }
        }
      }
      if (edge < 0) continue;

      const seen = new Set<number>();
      const add = (hub: number, minutes: number): void => {
        if (hub === train.stopStation[edge]) return;
        if (offsets.has(hub)) return;
        if (seen.has(hub)) return;
        seen.add(hub);
        const existing = stats.get(hub);
        if (!existing) {
          stats.set(hub, { minutes, trains: 1 });
          return;
        }
        existing.trains++;
        if (minutes < existing.minutes) existing.minutes = minutes;
      };

      if (forward) {
        for (let i = edge + 1; i < stops; i++) {
          add(train.stopStation[i], HubRecommender.minutesBetween(train.dep[edge], train.arr[i]) + edgeOffset);
        }
      } else {
        for (let i = 0; i < edge; i++) {
          add(train.stopStation[i], HubRecommender.minutesBetween(train.dep[i], train.arr[edge]) + edgeOffset);
        }
      }
    }
    return stats;
  }

  private static minutesBetween(start: number, end: number): number {
    let minutes = end - start;
    while (minutes < 0) minutes += 1440;
    return minutes;
  }
}

/** 结果文本适配器；CLI 与 Web 共用同一口径。 */
export function hubRecommendationText(
  hubs: HubRecommendation[],
  options: { title?: string; limit?: number } = {},
): string {
  if (hubs.length === 0) return '';
  const title = options.title || '可考虑的中转枢纽（仅统计两端直达车次，按车程排序）：';
  const limit = Math.min(hubs.length, Math.max(1, options.limit === undefined ? 10 : options.limit));
  const lines: string[] = [title];
  for (let i = 0; i < limit; i++) {
    const hub = hubs[i];
    lines.push(
      (i + 1) + '）' + hub.station +
      '  前段 ' + formatDuration(hub.prevMinutes) + ' / ' + hub.prevTrains + ' 趟' +
      '，后段 ' + formatDuration(hub.nextMinutes) + ' / ' + hub.nextTrains + ' 趟' +
      '，合计约 ' + formatDuration(hub.totalMinutes),
    );
  }
  return lines.join('\r\n');
}
