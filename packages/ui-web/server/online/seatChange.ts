/** 同车分段（车内换座）的停站切分：纯函数，便于离线测试。 */

import type { OnlineSeatStop } from './types';

export function normalizeStationName(name: string): string {
  return name.trim().replace(/站$/, '');
}

export function stopIndex(stops: readonly string[], name: string): number {
  const target = normalizeStationName(name);
  return stops.findIndex((stop) => normalizeStationName(stop) === target);
}

/**
 * 在 from 与 to 之间挑最多 max 个切分站，优选中点附近。
 * 端点本身不参与；没有中途停站时返回空数组。
 */
function candidateIndices(
  stops: readonly string[],
  from: string,
  to: string,
  max = 3,
): number[] {
  const fromIdx = stopIndex(stops, from);
  const toIdx = stopIndex(stops, to);
  if (fromIdx < 0 || toIdx <= fromIdx + 1) return [];
  const middle = (fromIdx + toIdx) / 2;
  const indices: number[] = [];
  for (let i = fromIdx + 1; i < toIdx; i++) indices.push(i);
  indices.sort((a, b) => Math.abs(a - middle) - Math.abs(b - middle) || a - b);
  const limit = Math.max(0, Math.floor(max));
  return indices.slice(0, limit);
}

export function splitCandidates(
  stops: readonly string[],
  from: string,
  to: string,
  max = 3,
): string[] {
  return candidateIndices(stops, from, to, max).map((index) => stops[index]);
}

/** 与 splitCandidates 相同，但保留切分站的日期偏移。 */
export function splitStopCandidates(
  stops: readonly OnlineSeatStop[],
  from: string,
  to: string,
  max = 3,
): OnlineSeatStop[] {
  const names = stops.map((stop) => stop.station);
  return candidateIndices(names, from, to, max).map((index) => stops[index]);
}

/** 解析 `formatHmWithDay` 的“次日 / 第N天”前缀；普通时刻为 0。 */
export function stopDayOffset(value: string): number {
  const text = value.trim();
  if (text.startsWith('次日')) return 1;
  const match = /^第(\d+)天/.exec(text);
  if (!match) return 0;
  return Math.max(0, Number(match[1]) - 1);
}
