/**
 * 车站大屏补录的「用户相关站」优先策略。
 *
 * 用户相关站 = 当前输入/历史地点对的起终点本身 + 这些地点对沿途的停靠站；
 * 无直达车次时用两侧车次共有的停靠站作为中转候选。
 * 本模块只做纯函数计算，不访问文件系统与网络，便于单元测试。
 */

import type { AppSettings } from './settings';
import { BIG_SCREEN_STATION_LIMIT, isRegionPriorityStation } from './regionPriority';
import type { TimetableRecord } from './types';

/** 一对起终点（方向敏感，仅用于去重）。 */
export interface UserStationPair {
  from: string;
  to: string;
}

/** 用户相关站总数上限，避免挤占京津冀/东北与高频兜底站的查询额度。 */
export const USER_STATION_LIMIT = 60;
/** 无直达车次时每个地点对最多采纳的中转候选站数。 */
export const TRANSFER_CANDIDATE_LIMIT = 8;
/** 最多采纳的地点对数（当前输入 1 对 + 历史 15 对）。 */
export const MAX_USER_PAIRS = 16;

const ENDPOINT_SCORE = 1_000_000_000_000;
const INTERMEDIATE_SCORE = 1_000_000_000;

interface TrainStops {
  names: string[];
  index: Map<string, number>;
}

/** 清洗站名：非字符串、空串与纯空白统一视为无效。 */
function cleanName(value: string): string {
  return typeof value === 'string' ? value.trim() : '';
}

/**
 * 从设置对象构造地点对：当前输入优先，其后按历史索引配对（最新在前）。
 *
 * @param settings 已加载的设置；不修改入参。
 * @returns 去重后的地点对，最多 16 对。
 */
export function buildUserPairs(settings: AppSettings): UserStationPair[] {
  const pairs: UserStationPair[] = [];
  const seen = new Set<string>();
  const add = (from: string, to: string): void => {
    const f = cleanName(from);
    const t = cleanName(to);
    if (!f || !t) return;
    const key = f + '\u0001' + t;
    if (seen.has(key)) return;
    seen.add(key);
    pairs.push({ from: f, to: t });
  };
  add(settings.fromStation, settings.toStation);
  const historyLength = Math.min(settings.fromHistory.length, settings.toHistory.length);
  for (let i = 0; i < historyLength && pairs.length < MAX_USER_PAIRS; i++) {
    add(settings.fromHistory[i], settings.toHistory[i]);
  }
  return pairs.slice(0, MAX_USER_PAIRS);
}

/** 把一键更新的中间车次记录转为「站名 → 序号」索引，重复调用方互不共享状态。 */
function buildTrainStops(records: TimetableRecord[]): TrainStops[] {
  const trains: TrainStops[] = [];
  if (!records) return trains;
  for (let i = 0; i < records.length; i++) {
    const lines = records[i] && records[i].stationLines ? records[i].stationLines : [];
    const names: string[] = [];
    const index = new Map<string, number>();
    for (let k = 0; k < lines.length; k++) {
      const line = lines[k];
      const tab = typeof line === 'string' ? line.indexOf('\t') : -1;
      if (tab <= 0) continue;
      const name = cleanName(line.slice(0, tab));
      if (!name || index.has(name)) continue;
      index.set(name, names.length);
      names.push(name);
    }
    if (names.length > 0) trains.push({ names, index });
  }
  return trains;
}

/**
 * 收集用户相关站：起终点、直达车次的区间内停靠站、无直达时的高频中转候选站。
 *
 * @param records 一键更新读取到的全部车次记录。
 * @param pairs 地点对，按新近度从高到低排列。
 * @returns 去重后的站名集合，最多 60 站；按「起终点 > 沿途频次 > 新近度 > 全局频次」保留。
 */
export function collectUserStations(records: TimetableRecord[], pairs: UserStationPair[]): Set<string> {
  const result = new Set<string>();
  if (!pairs || pairs.length === 0) return result;

  const trains = buildTrainStops(records);
  const globalFreq = new Map<string, number>();
  for (let i = 0; i < trains.length; i++) {
    const names = trains[i].names;
    for (let k = 0; k < names.length; k++) {
      globalFreq.set(names[k], (globalFreq.get(names[k]) || 0) + 1);
    }
  }

  const scores = new Map<string, number>();
  const bump = (name: string, score: number): void => {
    const clean = cleanName(name);
    if (!clean) return;
    if (!scores.has(clean) || scores.get(clean)! < score) scores.set(clean, score);
  };
  const hits = new Map<string, number>();
  const transferScores = new Map<string, number>();

  for (let i = 0; i < pairs.length; i++) {
    const from = cleanName(pairs[i].from);
    const to = cleanName(pairs[i].to);
    const recency = pairs.length - i;
    if (!from && !to) continue;
    if (!from || !to || from === to) {
      bump(from, ENDPOINT_SCORE + recency * 1_000_000);
      bump(to, ENDPOINT_SCORE + recency * 1_000_000);
      continue;
    }
    bump(from, ENDPOINT_SCORE + recency * 1_000_000 + (globalFreq.get(from) || 0));
    bump(to, ENDPOINT_SCORE + recency * 1_000_000 + (globalFreq.get(to) || 0));

    const fromTrains: TrainStops[] = [];
    const toTrains: TrainStops[] = [];
    let hasDirectTrain = false;
    for (let t = 0; t < trains.length; t++) {
      const train = trains[t];
      const fromIndex = train.index.get(from);
      const toIndex = train.index.get(to);
      const passesFrom = fromIndex !== undefined;
      const passesTo = toIndex !== undefined;
      if (passesFrom) fromTrains.push(train);
      if (passesTo) toTrains.push(train);
      if (!passesFrom || !passesTo) continue;
      hasDirectTrain = true;
      const start = Math.min(fromIndex!, toIndex!);
      const end = Math.max(fromIndex!, toIndex!);
      for (let k = start; k <= end; k++) {
        const name = train.names[k];
        hits.set(name, (hits.get(name) || 0) + 1);
      }
    }

    if (hasDirectTrain) continue;
    const toNames = new Set<string>();
    for (let t = 0; t < toTrains.length; t++) {
      const names = toTrains[t].names;
      for (let k = 0; k < names.length; k++) toNames.add(names[k]);
    }
    const candidates: string[] = [];
    const candidateSet = new Set<string>();
    for (let t = 0; t < fromTrains.length; t++) {
      const names = fromTrains[t].names;
      for (let k = 0; k < names.length; k++) {
        const name = names[k];
        if (name === from || name === to || !toNames.has(name) || candidateSet.has(name)) continue;
        candidateSet.add(name);
        candidates.push(name);
      }
    }
    candidates.sort((a, b) =>
      (globalFreq.get(b) || 0) - (globalFreq.get(a) || 0) || (a < b ? -1 : a > b ? 1 : 0));
    for (let k = 0; k < candidates.length && k < TRANSFER_CANDIDATE_LIMIT; k++) {
      const name = candidates[k];
      transferScores.set(name, Math.max(
        transferScores.get(name) || 0,
        INTERMEDIATE_SCORE + recency * 10 + (globalFreq.get(name) || 0),
      ));
    }
  }

  for (const entry of hits) {
    bump(entry[0], INTERMEDIATE_SCORE + entry[1] * 1_000 + (globalFreq.get(entry[0]) || 0));
  }
  for (const entry of transferScores) bump(entry[0], entry[1]);

  const ranked = Array.from(scores.entries()).sort((a, b) =>
    b[1] - a[1] || (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0));
  for (let i = 0; i < ranked.length && result.size < USER_STATION_LIMIT; i++) {
    result.add(ranked[i][0]);
  }
  return result;
}

/**
 * 三段式重排：用户相关站 → 京津冀/东北重点站 → 其余高频站。
 *
 * @param names 已按出现频率降序排列的站名列表。
 * @param userStations 用户相关站集合；可为空。
 * @param limit 候选总数上限，默认 200，且不超过核心统一的 200 站上限。
 * @returns 去重后三段有序的站名列表，每段内保持输入顺序。
 */
export function orderStationsByUserFirst(
  names: string[],
  userStations: Set<string>,
  limit: number = BIG_SCREEN_STATION_LIMIT,
): string[] {
  const capped = limit < 0 ? 0 : Math.min(Math.floor(limit), BIG_SCREEN_STATION_LIMIT);
  const user: string[] = [];
  const region: string[] = [];
  const others: string[] = [];
  const seen = new Set<string>();
  for (let i = 0; i < names.length; i++) {
    const name = cleanName(names[i]);
    if (!name || seen.has(name)) continue;
    seen.add(name);
    if (userStations && userStations.has(name)) user.push(name);
    else if (isRegionPriorityStation(name)) region.push(name);
    else others.push(name);
  }
  return user.concat(region, others).slice(0, capped);
}

/**
 * 把用户相关站中不在频率榜里的表外站补到候选列表头部。
 *
 * 用户输过但当前离线时刻表没有的站（冷门站/临客站）恰恰需要大屏发现，
 * 不能被频率榜过滤掉。保持输入顺序去重，不改动原数组。
 *
 * @param names 按出现频率降序排列的候选站名列表。
 * @param userStations 用户相关站集合；为空时不补站。
 * @returns 差集站在前、原频率榜在后的新数组。
 */
export function mergeMissingUserStations(names: string[], userStations: Set<string>): string[] {
  const seen = new Set<string>();
  const extra: string[] = [];
  for (const raw of names) {
    const name = cleanName(raw);
    if (name && !seen.has(name)) seen.add(name);
  }
  if (userStations) {
    for (const raw of userStations) {
      const name = cleanName(raw);
      if (!name || seen.has(name)) continue;
      seen.add(name);
      extra.push(name);
    }
  }
  return extra.concat(names);
}
