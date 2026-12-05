import type { TimetableData } from './timetable';
import type { BanRule, CityLeg, CityLinkSource, Leg } from './types';
import {
  hasArrivalLimit, isLeg, Journey, passArrivalAt, passBedRuleForCode, passJourneyConstraints,
} from './types';
import { haversine, parseIntStrict } from './text';
import type { MultiOptions } from './types';
import { lowerBound, stationDeparturesOf, type StationDepartures } from './stationIndex';
import { ServiceCalendar } from './serviceCalendar';

/** 束搜索状态：可下车换乘后再上同一趟车（MakeJourney 时合并连续同车段）。 */
class MultiState {
  station: number = -1;
  time: number = 0;
  trips: number = 0;
  firstDep: number = -1;
  parent: MultiState | null = null;
  trainId: number = -1;
  boardIdx: number = -1;
  alightIdx: number = -1;
  boardStation: number = -1;
  depAbs: number = 0;
  cityFrom: number = -1;
  cityTo: number = -1;
  cityMinutes: number = 0;
  citySource: CityLinkSource | null = null;
}

export interface MultiResult {
  journeys: Journey[];
  stats: string;
  truncated: boolean;
}

/** 极限换乘搜索：优先堆换乘次数，总时长必须在上限内。同步纯计算。 */
export class MultiTransferSearch {
  private data: TimetableData;
  private index: StationDepartures | null = null;
  private bans: BanRule[] = [];
  private bannedSchedules: ReadonlySet<string> = new Set<string>();
  private expanded: number = 0;
  private distKm: number[] | null = null;
  private distToId: string = '';
  private deadline: number = 0;
  private stateLimit: number = 0;
  private stoppedByStates: boolean = false;
  private stoppedByTime: boolean = false;

  constructor(data: TimetableData) {
    this.data = data;
  }

  search(fromId: number, toId: number, opt: MultiOptions): MultiResult {
    this.index = stationDeparturesOf(this.data);
    const destinations = this.destinationIds(toId, opt);
    this.ensureDist(destinations);
    this.bans = MultiTransferSearch.parseBans(opt.banned);
    this.bannedSchedules = opt.bannedSchedules;
    this.expanded = 0;
    this.stateLimit = opt.maxExpandedStates > 0 ? opt.maxExpandedStates : Number.POSITIVE_INFINITY;
    this.stoppedByStates = false;
    this.stoppedByTime = false;
    this.deadline = Date.now() + Math.max(5, opt.searchSeconds) * 1000;

    const root = new MultiState();
    root.station = fromId;
    root.time = opt.departEarliest;
    root.firstDep = -1;
    root.trips = 0;
    root.boardStation = -1;

    let beam: MultiState[] = [root];
    if (opt.includeSameCityAtStart) beam = beam.concat(this.withCity(beam, opt));
    const solutions: MultiState[] = [];
    const rounds = Math.max(1, Math.min(40, opt.maxTransfers + 1));
    let maxReached = 0;

    for (let round = 0; round < rounds; round++) {
      if (beam.length === 0) break;
      const expanded = this.expand(beam, toId, opt);
      if (expanded.length === 0) break;
      maxReached = Math.max(
        maxReached, this.collect(expanded, destinations, opt, solutions),
      );

      // 先剪枝再做同城松弛：同城边是附加边，只对能留在束里的状态展开，
      // 否则每轮状态数会翻倍，直接吃掉确定性预算。
      const kept = this.prune(expanded, opt);
      const city = this.withCity(kept, opt);
      maxReached = Math.max(
        maxReached, this.collect(city, destinations, opt, solutions),
      );
      beam = this.prune(kept.concat(city), opt);
    }

    const journeys = this.buildJourneys(solutions, opt);
    const truncated = this.stoppedByStates || this.stoppedByTime;
    let stats = '展开 ' + this.expanded + ' 个状态（单线程确定性展开），本次最多换乘 ' +
      maxReached + ' 次，候选 ' + journeys.length + ' 条';
    if (this.stoppedByStates) stats += '；已达到状态上限 ' + this.stateLimit + '，结果可能不完整';
    if (this.stoppedByTime) stats += '；已达到时间硬上限，结果可能不完整';
    return { journeys, stats, truncated };
  }

  /** 收集到达终点的状态；到达窗在解收集处生效，避免无效方案先占掉 topK 名额。 */
  private collect(
    states: MultiState[], destinations: number[], opt: MultiOptions, out: MultiState[],
  ): number {
    const limited = hasArrivalLimit(opt);
    let reached = 0;
    for (let i = 0; i < states.length; i++) {
      const s = states[i];
      if (destinations.indexOf(s.station) < 0) continue;
      // 目的城市按“到达任一车站”判断，不再补一段入城接驳。
      if (opt.includeSameCityAtDestination && s.cityTo >= 0) continue;
      if (s.trips - 1 < opt.minTransfers) continue;
      if (s.firstDep < 0) continue;
      if (s.time - s.firstDep > opt.maxTotalMinutes) continue;
      if (limited && !passArrivalAt(s.time, s.firstDep, opt)) continue;
      out.push(s);
      if (s.trips - 1 > reached) reached = s.trips - 1;
    }
    return reached;
  }

  private expand(beam: MultiState[], _toId: number, opt: MultiOptions): MultiState[] {
    const all: MultiState[] = [];
    for (let i = 0; i < beam.length; i++) {
      if (this.expanded >= this.stateLimit) {
        this.stoppedByStates = true;
        break;
      }
      if ((i & 127) === 0 && Date.now() > this.deadline) {
        this.stoppedByTime = true;
        break;
      }
      this.expandOne(beam[i], opt, all);
    }
    return all;
  }

  private expandOne(st: MultiState, opt: MultiOptions, sink: MultiState[]): void {
    const s = st.station;
    const limited = hasArrivalLimit(opt);
    // 限定换乘站：首次上车不受限，之后每次上车都必须落在允许的换乘站。
    if (st.trips > 0 && opt.restrictTransfers && opt.transferStations.size > 0 &&
      !opt.transferStations.has(s)) return;
    const index = this.index;
    if (index === null) return;
    // 窗口模式下每个日期已是独立实例，只允许接当前时刻之后的车。
    const windowed = this.data.windowed;
    const trains = index.train[s];
    if (!trains) return;
    const stops = index.stop[s];
    const times = index.time[s];

    const ready = st.time + (st.trips === 0 ? 0 : opt.minTransferMinutes);
    const from = lowerBound(times, ready);
    const waitLimit = ready + (st.trips === 0
      ? Math.max(opt.maxWaitMinutes, opt.maxTotalMinutes)
      : opt.maxWaitMinutes);

    let tried = 0;
    for (let k = from; k < times.length; k++) {
      const dep0 = times[k];
      if (dep0 > waitLimit) break;
      // 首段必须落在出发窗内；索引按出发钟点升序，越界即可整体停止。
      if (st.trips === 0 && dep0 > opt.departLatest) break;
      const ti = trains[k];
      const t = this.data.trains[ti];
      if (!MultiTransferSearch.isTypeOk(t.typeChar, opt)) continue;
      if (this.isBanned(t)) continue;
      if (!passBedRuleForCode(t.code, opt)) continue;

      if (windowed && ready > dep0) continue;
      const dayK = ready <= dep0 ? 0 : Math.floor((ready - dep0 + 1439) / 1440);
      const dep = dep0 + dayK * 1440;
      if (dep > waitLimit) continue;

      const b = stops[k];
      let alights = 0;
      for (let i = b + 1; i < t.stopCount() && alights < opt.maxAlightStops; i++) {
        const arr = t.arr[i] + dayK * 1440;
        if (Math.floor(arr / 1440) > opt.maxArrivalDays) break;
        if (arr <= st.time) continue;
        const fd = st.firstDep >= 0 ? st.firstDep : dep;
        if (limited && MultiTransferSearch.arrivalBlocked(arr, fd, opt)) break;
        const total = arr - fd;
        if (total > opt.maxTotalMinutes) break;
        alights++;

        const sid = t.stopStation[i];
        // 与普通模式一致：不回到链条上已有的站，避免同城接驳把旅程变成来回绕行。
        if (sid === st.boardStation || this.chainHasStation(st, sid)) continue;
        const ns = new MultiState();
        ns.station = sid;
        ns.time = arr;
        ns.trips = st.trips + 1;
        ns.firstDep = st.firstDep >= 0 ? st.firstDep : dep;
        ns.parent = st;
        ns.trainId = ti;
        ns.boardIdx = b;
        ns.alightIdx = i;
        ns.boardStation = s;
        ns.depAbs = dep;
        sink.push(ns);
        this.expanded++;
      }
      tried++;
      if (tried > 4000) break;
    }
  }

  /**
   * 同城接驳：不增加乘车段数，只推进时刻与位置。根状态只在
   * `includeSameCityAtStart` 时展开，其余状态只在 `allowSameCityTransfer` 时展开。
   * 只返回新增的同城状态；调用方把原状态与返回值拼接，同城边是附加边。
   */
  private withCity(states: MultiState[], opt: MultiOptions): MultiState[] {
    const out: MultiState[] = [];
    for (let i = 0; i < states.length; i++) {
      if (this.stoppedByStates) break;
      const st = states[i];
      if (st.trips === 0 ? !opt.includeSameCityAtStart : !opt.allowSameCityTransfer) continue;
      const station = this.data.stations[st.station];
      if (!station || station.links.length === 0) continue;
      for (let li = 0; li < station.links.length; li++) {
        if (this.expanded >= this.stateLimit) {
          this.stoppedByStates = true;
          break;
        }
        const link = station.links[li];
        if (link.to === st.station || this.chainHasStation(st, link.to)) continue;
        const ns = new MultiState();
        ns.station = link.to;
        ns.time = st.time + link.minutes + (st.trips === 0 ? 0 : opt.minTransferMinutes);
        ns.trips = st.trips;
        ns.firstDep = st.firstDep;
        ns.parent = st;
        ns.cityFrom = st.station;
        ns.cityTo = link.to;
        ns.cityMinutes = link.minutes;
        ns.citySource = link.source || null;
        out.push(ns);
        this.expanded++;
      }
    }
    return out;
  }

  private chainHasStation(st: MultiState, station: number): boolean {
    let p: MultiState | null = st;
    let guard = 0;
    while (p !== null && guard < 64) {
      if (p.station === station) return true;
      p = p.parent;
      guard++;
    }
    return false;
  }

  /**
   * 到达窗已不可能满足：到达日超过 1 天，或已在第 1 天且钟点越过上限。
   * 时刻只会继续增加，之后任何一段都回不到窗口内。
   */
  private static arrivalBlocked(arr: number, firstDep: number, opt: MultiOptions): boolean {
    const offset = Math.floor(arr / 1440) - Math.floor(firstDep / 1440);
    if (offset > 1) return true;
    if (offset !== 1) return false;
    return ((arr % 1440) + 1440) % 1440 > opt.arriveLatest;
  }

  private prune(next: MultiState[], opt: MultiOptions): MultiState[] {
    next.sort((a, b) => {
      const sa = this.score(a);
      const sb = this.score(b);
      if (sa !== sb) return sa - sb;
      const c = a.time - b.time;
      if (c !== 0) return c;
      return b.trips - a.trips;
    });
    const keep: MultiState[] = [];
    const kept = new Set<MultiState>();
    const seenAt = new Set<string>();
    const perStation = new Map<number, number>();
    const perStationCap = Math.max(8, Math.floor(opt.beamWidth / 60));
    const take = (s: MultiState): boolean => {
      const key = s.station + '|' + s.time;
      if (seenAt.has(key) || kept.has(s)) return false;
      const cnt = perStation.get(s.station) || 0;
      if (cnt >= perStationCap) return false;
      seenAt.add(key);
      kept.add(s);
      perStation.set(s.station, cnt + 1);
      keep.push(s);
      return keep.length >= opt.beamWidth;
    };
    // 近距离保留：长途路线在束里常被“已经快到终点”的状态挤掉，
    // 每站先留一个离终点最近的状态，再按评分补满。
    if (opt.allowOvernightTransfer && this.distKm) {
      const bestByStation = new Map<number, MultiState>();
      for (let i = 0; i < next.length; i++) {
        const s = next[i];
        if (!bestByStation.has(s.station)) bestByStation.set(s.station, s);
      }
      const near = Array.from(bestByStation.values())
        .filter((s) => (this.distKm as number[])[s.station] >= 0)
        .sort((a, b) =>
          (this.distKm as number[])[a.station] - (this.distKm as number[])[b.station]);
      const reserve = Math.floor(opt.beamWidth / 2);
      for (let i = 0; i < near.length && keep.length < reserve; i++) take(near[i]);
    }
    for (let i = 0; i < next.length; i++) {
      if (take(next[i])) break;
    }
    return keep;
  }

  private score(s: MultiState): number {
    if (!this.distKm) return s.time;
    const d = s.station >= 0 && s.station < this.distKm.length ? this.distKm[s.station] : -1;
    if (d < 0) return s.time + 600;
    return s.time + Math.floor(d * 0.4);
  }

  private destinationIds(toId: number, opt: MultiOptions): number[] {
    const ids = [toId];
    if (!opt.includeSameCityAtDestination) return ids;
    const links = this.data.stations[toId]?.links || [];
    for (let i = 0; i < links.length; i++) {
      if (links[i].to !== toId && ids.indexOf(links[i].to) < 0) ids.push(links[i].to);
    }
    return ids;
  }

  private ensureDist(destIds: number[]): void {
    const key = destIds.join(',');
    if (this.distKm && this.distToId === key) return;
    this.distToId = key;
    const n = this.data.stations.length;
    this.distKm = new Array<number>(n);
    for (let i = 0; i < n; i++) {
      const st = this.data.stations[i];
      let best = -1;
      for (let d = 0; d < destIds.length; d++) {
        const dest = this.data.stations[destIds[d]];
        if (!st.hasCoord || !dest.hasCoord) continue;
        const km = Math.floor(haversine(st.lon, st.lat, dest.lon, dest.lat));
        if (best < 0 || km < best) best = km;
      }
      this.distKm[i] = best;
    }
  }

  private buildJourneys(solutions: MultiState[], opt: MultiOptions): Journey[] {
    const list: Journey[] = [];
    const seen = new Set<string>();
    solutions.sort((a, b) => {
      if (a.trips !== b.trips) return b.trips - a.trips;
      return (a.time - a.firstDep) - (b.time - b.firstDep);
    });
    for (let i = 0; i < solutions.length; i++) {
      const j = this.makeJourney(solutions[i]);
      if (!j || j.legs.length === 0) continue;
      if (j.transferCount() < opt.minTransfers) continue;
      if (j.duration() > opt.maxTotalMinutes) continue;
      if (!passJourneyConstraints(j, opt)) continue;
      const sig = j.signature();
      if (seen.has(sig)) continue;
      seen.add(sig);
      list.push(j);
      if (list.length >= opt.topK) break;
    }
    return list;
  }

  private makeJourney(last: MultiState): Journey | null {
    const chain: MultiState[] = [];
    let s: MultiState | null = last;
    let guard = 0;
    while (s !== null && (s.trainId >= 0 || s.cityFrom >= 0) && guard < 64) {
      chain.push(s);
      s = s.parent;
      guard++;
    }
    chain.reverse();
    if (chain.length === 0) return null;

    const j = new Journey();
    for (let i = 0; i < chain.length; i++) {
      const st = chain[i];
      if (st.trainId < 0) {
        const city: CityLeg = {
          fromStation: st.cityFrom,
          toStation: st.cityTo,
          startAbs: st.parent !== null ? st.parent.time : st.time - st.cityMinutes,
          endAbs: st.time,
          minutes: st.cityMinutes,
          source: st.citySource || undefined,
        };
        j.cityLegs.push(city);
        j.sequence.push(city);
        continue;
      }
      const t = this.data.trains[st.trainId];
      const tail = j.sequence.length > 0 ? j.sequence[j.sequence.length - 1] : null;
      if (tail !== null && isLeg(tail) && tail.trainId === st.trainId && st.depAbs >= tail.arrAbs) {
        tail.toStation = t.stopStation[st.alightIdx];
        tail.arrAbs = st.time;
        continue;
      }
      const leg: Leg = {
        trainId: st.trainId,
        code: t.code,
        fromStation: t.stopStation[st.boardIdx],
        toStation: t.stopStation[st.alightIdx],
        depAbs: st.depAbs,
        arrAbs: st.time,
        serviceDate: t.serviceDate,
      };
      j.legs.push(leg);
      j.sequence.push(leg);
    }
    if (j.legs.length === 0) return null;
    j.firstDep = j.legs[0].depAbs;
    j.arrival = j.legs[j.legs.length - 1].arrAbs;
    let hs = 0;
    for (let i = 0; i < j.legs.length; i++) {
      const c = this.data.trains[j.legs[i].trainId].typeChar;
      if (c === 'X' || c === 'G' || c === 'D' || c === 'C' || c === 'S') hs++;
    }
    j.highSpeedLegs = hs;
    return j;
  }

  private static isTypeOk(typeChar: string, opt: MultiOptions): boolean {
    if (!opt.allowedTypes || opt.allowedTypes.size === 0) return true;
    return opt.allowedTypes.has(typeChar);
  }

  private isBanned(
    t: { typeChar: string; numberValue: number; tail: string; code?: string; serviceDate?: string },
  ): boolean {
    if (this.bannedSchedules.size > 0 && t.code) {
      const key = ServiceCalendar.scheduleKey(t.code, t.serviceDate || '');
      if (key && this.bannedSchedules.has(key)) return true;
    }
    if (!this.bans || this.bans.length === 0) return false;
    for (let i = 0; i < this.bans.length; i++) {
      const r = this.bans[i];
      if (r.type !== t.typeChar) continue;
      if (r.matchAny) return true;
      if (t.numberValue < r.min || t.numberValue > r.max) continue;
      if (r.tail && r.tail.toUpperCase() !== t.tail.toUpperCase()) continue;
      return true;
    }
    return false;
  }

  /** 支持尾缀的屏蔽规则：G1234A / Z9830-9999。 */
  static parseBans(items: string[]): BanRule[] {
    const list: BanRule[] = [];
    if (!items) return list;
    for (let i = 0; i < items.length; i++) {
      const s = (items[i] || '').trim().toUpperCase();
      const tokens = s.split(/[,，;；\s\t\r\n]+/).filter((x) => x.length > 0);
      for (let t = 0; t < tokens.length; t++) {
        const token = tokens[t];
        if (!token) continue;
        const type = token.charAt(0);
        if (type < 'A' || type > 'Z') continue;
        const rest = token.slice(1);
        const rule: BanRule = { type, min: -1, max: 99999, matchAny: false, tail: '' };
        const dash = rest.indexOf('-');
        if (dash < 0) {
          const parts = MultiTransferSearch.splitNumber(rest);
          rule.min = parts.number;
          rule.max = parts.number;
          rule.tail = parts.tail;
          rule.matchAny = parts.number < 0;
        } else {
          const a = MultiTransferSearch.splitNumber(rest.slice(0, dash));
          const b = MultiTransferSearch.splitNumber(rest.slice(dash + 1));
          rule.min = a.number;
          rule.max = b.number < 0 ? 99999 : b.number;
          rule.tail = a.tail;
          rule.matchAny = a.number < 0 && b.number < 0;
        }
        list.push(rule);
      }
    }
    return list;
  }

  private static splitNumber(text: string): { number: number; tail: string } {
    let i = 0;
    while (i < text.length && /\d/.test(text.charAt(i))) i++;
    if (i === 0) return { number: -1, tail: '' };
    const n = parseIntStrict(text.slice(0, i));
    return { number: Number.isNaN(n) ? -1 : n, tail: text.slice(i) };
  }
}
