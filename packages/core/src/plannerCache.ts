/** 规划结果的持久化编解码与数据指纹；不依赖任何平台存储实现。 */
import type { SeatRules } from './seatRules';
import type { TimetableData } from './timetable';
import { isLeg, Journey } from './types';
import type { CityLeg, Leg, SequenceItem } from './types';

/** 编解码或规划语义变化时递增，旧缓存自然失效。 */
export const PLANNER_CACHE_VERSION = 1;

/** CLI / Web 服务端注入的同步持久化存储；失败必须由调用方按缓存未命中处理。 */
export interface PlannerResultCache {
  get(dataKey: string, key: string): string | null;
  set(dataKey: string, key: string, value: string): void;
  delete(dataKey: string, key: string): void;
}

export interface CachedPlanResult {
  journeys: Journey[];
  stats: string;
}

interface EncodedJourney {
  legs: Leg[];
  cityLegs: CityLeg[];
  sequence: number[];
  firstDep: number;
  arrival: number;
  highSpeedLegs: number;
}

interface EncodedPlan {
  version: number;
  stats: string;
  journeys: EncodedJourney[];
}

function sequenceCode(item: SequenceItem, legs: Map<Leg, number>, cities: Map<CityLeg, number>): number {
  if (isLeg(item)) {
    const index = legs.get(item);
    return index === undefined ? 0 : index + 1;
  }
  const index = cities.get(item);
  return index === undefined ? 0 : -(index + 1);
}

/** 返回 null 表示行程结构不完整；调用方应放弃写缓存而不是写坏数据。 */
export function encodePlannerResult(result: CachedPlanResult): string | null {
  const journeys: EncodedJourney[] = [];
  for (let i = 0; i < result.journeys.length; i++) {
    const journey = result.journeys[i];
    const legs = new Map<Leg, number>();
    const cities = new Map<CityLeg, number>();
    for (let k = 0; k < journey.legs.length; k++) legs.set(journey.legs[k], k);
    for (let k = 0; k < journey.cityLegs.length; k++) cities.set(journey.cityLegs[k], k);
    const sequence: number[] = [];
    for (let k = 0; k < journey.sequence.length; k++) {
      const code = sequenceCode(journey.sequence[k], legs, cities);
      if (code === 0) return null;
      sequence.push(code);
    }
    journeys.push({
      legs: journey.legs,
      cityLegs: journey.cityLegs,
      sequence,
      firstDep: journey.firstDep,
      arrival: journey.arrival,
      highSpeedLegs: journey.highSpeedLegs,
    });
  }
  const payload: EncodedPlan = {
    version: PLANNER_CACHE_VERSION,
    stats: result.stats,
    journeys,
  };
  return JSON.stringify(payload);
}

function decodeLeg(value: unknown): Leg | null {
  if (!value || typeof value !== 'object') return null;
  const raw = value as Record<string, unknown>;
  const trainId = Number(raw.trainId);
  const fromStation = Number(raw.fromStation);
  const toStation = Number(raw.toStation);
  const depAbs = Number(raw.depAbs);
  const arrAbs = Number(raw.arrAbs);
  if (![trainId, fromStation, toStation, depAbs, arrAbs].every(Number.isFinite)) return null;
  return {
    trainId,
    code: String(raw.code || ''),
    fromStation,
    toStation,
    depAbs,
    arrAbs,
    serviceDate: String(raw.serviceDate || ''),
  };
}

function decodeCityLeg(value: unknown): CityLeg | null {
  if (!value || typeof value !== 'object') return null;
  const raw = value as Record<string, unknown>;
  const fromStation = Number(raw.fromStation);
  const toStation = Number(raw.toStation);
  const startAbs = Number(raw.startAbs);
  const endAbs = Number(raw.endAbs);
  const minutes = Number(raw.minutes);
  if (![fromStation, toStation, startAbs, endAbs, minutes].every(Number.isFinite)) return null;
  const source = raw.source === 'local' || raw.source === 'official' || raw.source === 'auto'
    ? raw.source
    : undefined;
  return { fromStation, toStation, startAbs, endAbs, minutes, source };
}

/** 任何字段异常都返回 null，让调用方删除坏缓存并重算。 */
export function decodePlannerResult(text: string): CachedPlanResult | null {
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch (_error) {
    return null;
  }
  if (!parsed || typeof parsed !== 'object') return null;
  const raw = parsed as Record<string, unknown>;
  if (Number(raw.version) !== PLANNER_CACHE_VERSION) return null;
  if (typeof raw.stats !== 'string' || !Array.isArray(raw.journeys)) return null;

  const journeys: Journey[] = [];
  for (let i = 0; i < raw.journeys.length; i++) {
    const item = raw.journeys[i] as Record<string, unknown> | null;
    if (!item || !Array.isArray(item.legs) || !Array.isArray(item.cityLegs) ||
      !Array.isArray(item.sequence)) return null;
    const legs: Leg[] = [];
    for (let k = 0; k < item.legs.length; k++) {
      const leg = decodeLeg(item.legs[k]);
      if (!leg) return null;
      legs.push(leg);
    }
    const cityLegs: CityLeg[] = [];
    for (let k = 0; k < item.cityLegs.length; k++) {
      const city = decodeCityLeg(item.cityLegs[k]);
      if (!city) return null;
      cityLegs.push(city);
    }
    const sequence: SequenceItem[] = [];
    for (let k = 0; k < item.sequence.length; k++) {
      const code = Number(item.sequence[k]);
      if (!Number.isInteger(code) || code === 0) return null;
      if (code > 0) {
        const leg = legs[code - 1];
        if (!leg) return null;
        sequence.push(leg);
      } else {
        const city = cityLegs[-code - 1];
        if (!city) return null;
        sequence.push(city);
      }
    }
    if (sequence.length !== legs.length + cityLegs.length) return null;
    const firstDep = Number(item.firstDep);
    const arrival = Number(item.arrival);
    const highSpeedLegs = Number(item.highSpeedLegs);
    if (![firstDep, arrival, highSpeedLegs].every(Number.isFinite)) return null;
    const journey = new Journey();
    journey.legs = legs;
    journey.cityLegs = cityLegs;
    journey.sequence = sequence;
    journey.firstDep = firstDep;
    journey.arrival = arrival;
    journey.highSpeedLegs = highSpeedLegs;
    journeys.push(journey);
  }
  return { journeys, stats: raw.stats };
}

/** 稳定的卧铺规则指纹，避免把进程内对象 ID 带进持久化键。 */
export function seatRulesCacheKey(rules: SeatRules | null): string {
  if (!rules) return '';
  return [
    rules.allSleeperPrefixes.join(','),
    [...rules.allSleeperWhite].sort().join(','),
    [...rules.allSleeperBlack].sort().join(','),
    [...rules.softOnly].sort().join(','),
  ].join('\u0001');
}

class Fingerprint {
  private first: number = 2166136261;
  private second: number = 2246822519;

  number(value: number): void {
    const v = Number.isFinite(value) ? Math.trunc(value) : 0;
    this.first = Math.imul(this.first ^ v, 16777619);
    this.second = Math.imul(this.second ^ v, 3266489917);
    this.second ^= this.second >>> 13;
  }

  text(value: string): void {
    this.number(value.length);
    for (let i = 0; i < value.length; i++) this.number(value.charCodeAt(i));
  }

  digest(): string {
    return (this.first >>> 0).toString(36) + '-' + (this.second >>> 0).toString(36);
  }
}

/**
 * 时刻表内容指纹。站点、同城边、车次、停站与时刻都参与，
 * 单趟覆盖或按查询补全改了内容也会得到新作用域。
 */
export function timetableCacheKey(data: TimetableData): string {
  const hash = new Fingerprint();
  hash.text('timetable-v1');
  hash.text(data.dataVersion);
  hash.text(data.serviceDate);
  hash.text(data.asOfDate);
  hash.text(data.windowStartDate);
  hash.number(data.windowed ? 1 : 0);
  hash.number(data.stations.length);
  hash.number(data.trains.length);
  for (let i = 0; i < data.snapshotDates.length; i++) hash.text(data.snapshotDates[i]);

  for (let i = 0; i < data.stations.length; i++) {
    const station = data.stations[i];
    hash.number(station.id);
    hash.text(station.name);
    hash.number(station.links.length);
    for (let k = 0; k < station.links.length; k++) {
      const link = station.links[k];
      hash.number(link.to);
      hash.number(link.minutes);
      hash.text(link.source || '');
    }
  }

  for (let i = 0; i < data.trains.length; i++) {
    const train = data.trains[i];
    hash.text(train.code);
    hash.text(train.typeChar);
    hash.text(train.serviceDate);
    hash.text(train.scheduleKey);
    hash.number(train.numberValue);
    hash.number(train.cancelled ? 1 : 0);
    hash.number(train.groupId);
    const count = train.stopCount();
    hash.number(count);
    for (let k = 0; k < count; k++) {
      hash.number(train.stopStation[k]);
      hash.number(train.arr[k]);
      hash.number(train.dep[k]);
    }
  }
  return hash.digest();
}
