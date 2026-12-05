import type { TimetableData } from './timetable';

/**
 * 站级发车索引：站 ID → 按发车绝对分钟升序的 (trainIdx, stopIdx)。
 *
 * 它只回答“哪些车次在这站发、几点发”，是否接得上仍由展开时的
 * `ready <= dep` 判定，不把时间条件固化成边权。
 *
 * 数组按站稀疏存放，没有车次的站为 undefined。
 */
export interface StationDepartures {
  train: number[][];
  stop: number[][];
  time: number[][];
}

const cache = new WeakMap<TimetableData, StationDepartures>();

/** 索引生命周期跟随 TimetableData：同一份数据只构建一次。 */
export function stationDeparturesOf(data: TimetableData): StationDepartures {
  const hit = cache.get(data);
  if (hit !== undefined) return hit;
  const built = buildStationDepartures(data);
  cache.set(data, built);
  return built;
}

export function buildStationDepartures(data: TimetableData): StationDepartures {
  const n = data.stations.length;
  const lt: number[][] = new Array(n);
  const ls: number[][] = new Array(n);
  const lm: number[][] = new Array(n);
  for (let ti = 0; ti < data.trains.length; ti++) {
    const t = data.trains[ti];
    for (let i = 0; i < t.stopCount(); i++) {
      const s = t.stopStation[i];
      if (!lt[s]) {
        lt[s] = [];
        ls[s] = [];
        lm[s] = [];
      }
      lt[s].push(ti);
      ls[s].push(i);
      lm[s].push(t.dep[i]);
    }
  }

  const index: StationDepartures = {
    train: new Array(n),
    stop: new Array(n),
    time: new Array(n),
  };
  for (let s = 0; s < n; s++) {
    const a = lt[s];
    if (!a) continue;
    const b = ls[s];
    const c = lm[s];
    // 按出发时间升序；原始插入下标做稳定 tie-break，结果与旧实现逐位一致。
    const order = new Array<number>(a.length);
    for (let i = 0; i < a.length; i++) order[i] = i;
    order.sort((x, y) => c[x] - c[y] || x - y);
    const na = new Array<number>(a.length);
    const nb = new Array<number>(a.length);
    const nc = new Array<number>(a.length);
    for (let i = 0; i < order.length; i++) {
      const src = order[i];
      na[i] = a[src];
      nb[i] = b[src];
      nc[i] = c[src];
    }
    index.train[s] = na;
    index.stop[s] = nb;
    index.time[s] = nc;
  }
  return index;
}

/** 第一个 `times[i] >= value` 的下标；全小则返回 times.length。 */
export function lowerBound(times: number[], value: number): number {
  let lo = 0;
  let hi = times.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (times[mid] < value) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}
