/** 轮次前沿的持久化编解码；不依赖任何平台存储实现。 */
import { Label, type Rounds } from './plannerLabel';

/** 编解码或标签语义变化时递增，旧缓存自然失效。 */
export const FRONTIER_CACHE_VERSION = 2;
const MAX_ROUNDS = 32;
const MAX_LABELS = 1_000_000;

export interface FrontierState {
  rounds: Rounds;
  terminal: Rounds;
}

/** CLI / Web 服务端注入的前沿存储；失败必须由调用方按缓存未命中处理。 */
export interface PlannerFrontierCache {
  getFrontier(dataKey: string, key: string): string | null;
  setFrontier(dataKey: string, key: string, value: string): void;
  deleteFrontier(dataKey: string, key: string): void;
}

type EncodedLabel = [
  arr: number,
  firstDep: number,
  trips: number,
  trainId: number,
  boardIdx: number,
  alightIdx: number,
  dayOffset: number,
  cityFrom: number,
  cityTo: number,
  cityMinutes: number,
  citySource: number,
  fromStart: number,
  hsLegs: number,
  pred: number,
];

interface EncodedFrontier {
  version: number;
  labels: EncodedLabel[];
  rounds: Array<Array<number[] | null>>;
  terminal?: Array<Array<number[] | null>>;
}

function sourceCode(source: Label['citySource']): number {
  if (source === 'local') return 1;
  if (source === 'official') return 2;
  if (source === 'auto') return 3;
  return 0;
}

function decodeSource(code: number): Label['citySource'] {
  if (code === 1) return 'local';
  if (code === 2) return 'official';
  if (code === 3) return 'auto';
  return null;
}

/** 返回 null 表示前沿结构不完整；调用方应放弃写缓存而不是写坏数据。 */
export function encodeFrontier(rounds: Rounds, terminal?: Rounds): string | null {
  const labels: Label[] = [];
  const refs = new Map<Label, number>();
  const pending: Label[] = [];
  const collect = (source: Rounds | undefined): void => {
    if (!source) return;
    for (let r = 0; r < source.length; r++) {
      const round = source[r];
      for (let s = 0; s < round.length; s++) {
        const list = round[s];
        if (!list) continue;
        for (let i = 0; i < list.length; i++) {
          pending.push(list[i]);
        }
      }
    }
  };
  collect(rounds);
  collect(terminal);

  // 支配剪枝会移除仍被其他标签引用的前驱；这些隐藏标签也要一起编码，
  // 否则恢复后无法回溯完整行程。
  while (pending.length > 0) {
    const label = pending.pop() as Label;
    if (refs.has(label)) continue;
    refs.set(label, labels.length);
    labels.push(label);
    if (label.pred) pending.push(label.pred);
  }
  if (labels.length > MAX_LABELS) return null;

  const encodedLabels: EncodedLabel[] = [];
  for (let i = 0; i < labels.length; i++) {
    const label = labels[i];
    const pred = label.pred ? refs.get(label.pred) : -1;
    if (pred === undefined) return null;
    encodedLabels.push([
      label.arr,
      label.firstDep,
      label.trips,
      label.trainId,
      label.boardIdx,
      label.alightIdx,
      label.dayOffset,
      label.cityFrom,
      label.cityTo,
      label.cityMinutes,
      sourceCode(label.citySource),
      label.fromStart ? 1 : 0,
      label.hsLegs,
      pred,
    ]);
  }

  const encodeRounds = (source: Rounds): Array<Array<number[] | null>> | null => {
    const encodedRounds: Array<Array<number[] | null>> = [];
    for (let r = 0; r < source.length; r++) {
      const round = source[r];
      const encodedRound: Array<number[] | null> = [];
      for (let s = 0; s < round.length; s++) {
        const list = round[s];
        if (!list) {
          encodedRound.push(null);
          continue;
        }
        const indices: number[] = [];
        for (let i = 0; i < list.length; i++) {
          const index = refs.get(list[i]);
          if (index === undefined) return null;
          indices.push(index);
        }
        encodedRound.push(indices);
      }
      encodedRounds.push(encodedRound);
    }
    return encodedRounds;
  };

  const encodedRounds = encodeRounds(rounds);
  if (encodedRounds === null) return null;
  let encodedTerminal: Array<Array<number[] | null>> | undefined;
  if (terminal) {
    if (terminal.length !== rounds.length) return null;
    const encoded = encodeRounds(terminal);
    if (encoded === null) return null;
    encodedTerminal = encoded;
  }

  const payload: EncodedFrontier = {
    version: FRONTIER_CACHE_VERSION,
    labels: encodedLabels,
    rounds: encodedRounds,
  };
  if (encodedTerminal) payload.terminal = encodedTerminal;
  return JSON.stringify(payload);
}

function isInt(value: unknown): value is number {
  return typeof value === 'number' && Number.isInteger(value) && Number.isFinite(value);
}

/** 任何字段异常都返回 null，让调用方删除坏缓存并重算。 */
export function decodeFrontierState(
  text: string,
  stationCount: number,
  trainCount: number,
): FrontierState | null {
  if (!Number.isInteger(stationCount) || stationCount <= 0) return null;
  if (!Number.isInteger(trainCount) || trainCount < 0) return null;

  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch (_error) {
    return null;
  }
  if (!parsed || typeof parsed !== 'object') return null;
  const raw = parsed as Record<string, unknown>;
  if (Number(raw.version) !== FRONTIER_CACHE_VERSION) return null;
  if (!Array.isArray(raw.labels) || !Array.isArray(raw.rounds)) return null;
  if (raw.rounds.length === 0 || raw.rounds.length > MAX_ROUNDS) return null;
  if (raw.labels.length > MAX_LABELS) return null;

  const flat: Label[] = [];
  const predIndex = new Int32Array(raw.labels.length);
  predIndex.fill(-1);

  for (let i = 0; i < raw.labels.length; i++) {
    const item = raw.labels[i];
    if (!Array.isArray(item) || item.length !== 14) return null;
    for (let k = 0; k < 13; k++) {
      if (!isInt(item[k])) return null;
    }
    const label = new Label();
    label.arr = item[0] as number;
    label.firstDep = item[1] as number;
    label.trips = item[2] as number;
    label.trainId = item[3] as number;
    label.boardIdx = item[4] as number;
    label.alightIdx = item[5] as number;
    label.dayOffset = item[6] as number;
    label.cityFrom = item[7] as number;
    label.cityTo = item[8] as number;
    label.cityMinutes = item[9] as number;
    const source = item[10] as number;
    if (source < 0 || source > 3) return null;
    label.citySource = decodeSource(source);
    const fromStart = item[11] as number;
    if (fromStart !== 0 && fromStart !== 1) return null;
    label.fromStart = fromStart === 1;
    label.hsLegs = item[12] as number;
    if (label.trainId < -1 || label.trainId >= trainCount) return null;
    if (label.boardIdx < -1 || label.alightIdx < -1) return null;
    if (label.cityFrom < -1 || label.cityFrom >= stationCount) return null;
    if (label.cityTo < -1 || label.cityTo >= stationCount) return null;
    if (label.cityMinutes < 0) return null;
    if (label.trips < 0 || label.hsLegs < 0) return null;
    const pred = item[13] as number;
    if (pred < -1 || pred >= raw.labels.length) return null;
    predIndex[i] = pred;
    flat.push(label);
  }

  const decodeRounds = (encodedRounds: unknown[]): Rounds | null => {
    const rounds: Rounds = [];
    const visible = new Uint8Array(flat.length);
    for (let r = 0; r < encodedRounds.length; r++) {
      const rawRound: unknown = encodedRounds[r];
      if (!Array.isArray(rawRound) || rawRound.length !== stationCount) return null;
      const round: Array<Label[] | undefined> = new Array<Label[] | undefined>(stationCount);
      rounds.push(round);

      for (let s = 0; s < stationCount; s++) {
        const rawList: unknown = rawRound[s];
        if (rawList === null) continue;
        if (!Array.isArray(rawList)) return null;
        if (rawList.length === 0) {
          round[s] = [];
          continue;
        }
        const list: Label[] = [];
        round[s] = list;
        for (let i = 0; i < rawList.length; i++) {
          const index = rawList[i];
          if (!isInt(index) || index < 0 || index >= flat.length) return null;
          if (visible[index]) return null;
          visible[index] = 1;
          list.push(flat[index]);
        }
      }
    }
    return rounds;
  };

  const rounds = decodeRounds(raw.rounds as unknown[]);
  if (rounds === null) return null;
  let terminal = rounds;
  if (raw.terminal !== undefined) {
    if (!Array.isArray(raw.terminal) || raw.terminal.length !== raw.rounds.length) {
      return null;
    }
    const decoded = decodeRounds(raw.terminal as unknown[]);
    if (decoded === null) return null;
    terminal = decoded;
  }

  for (let i = 0; i < flat.length; i++) {
    const pred = predIndex[i];
    if (pred < 0) continue;
    if (pred === i) return null;
    flat[i].pred = flat[pred];
  }

  const state = new Uint8Array(flat.length);
  for (let i = 0; i < flat.length; i++) {
    if (state[i] === 2) continue;
    const path: number[] = [];
    let cur = i;
    while (cur !== -1 && state[cur] === 0) {
      state[cur] = 1;
      path.push(cur);
      cur = predIndex[cur];
    }
    if (cur !== -1 && state[cur] === 1) return null;
    for (let k = 0; k < path.length; k++) state[path[k]] = 2;
  }

  return { rounds, terminal };
}

/** 兼容只关心展开前沿的调用方；终点候选由 `decodeFrontierState` 返回。 */
export function decodeFrontier(
  text: string,
  stationCount: number,
  trainCount: number,
): Rounds | null {
  return decodeFrontierState(text, stationCount, trainCount)?.rounds ?? null;
}
