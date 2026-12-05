/** 出发时间窗筛选：三种模式统一生效，首段出发钟点必须落在窗内。 */
import { describe, expect, it } from 'bun:test';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { NodeBridge } from './nodeBridge';
import { SearchEngine } from '../src/searchEngine';
import { DESKTOP_PROFILE, SearchOptions } from '../src/types';
import type { SearchMode } from '../src/index';

const here = path.dirname(fileURLToPath(import.meta.url));
const dataDir = path.resolve(here, '../../../data/base');
const MODES: SearchMode[] = ['normal', 'multi', 'split'];

function makeOpt(departEarliest: number, departLatest: number): SearchOptions {
  const opt = new SearchOptions();
  opt.maxTransfers = 3;
  opt.minTransferMinutes = 5;
  opt.topK = 20;
  opt.departEarliest = departEarliest;
  opt.departLatest = departLatest;
  opt.arriveEarliest = 0;
  opt.arriveLatest = 1439;
  opt.maxArrivalDays = 4;
  return opt;
}

function clockOf(abs: number): number {
  return ((abs % 1440) + 1440) % 1440;
}

function expectWithinWindow(out: { journeys: Array<{ firstDep: number }> }, lo: number, hi: number, label: string): void {
  for (const j of out.journeys) {
    const clock = clockOf(j.firstDep);
    expect(clock, label + ' 存在窗外出方案').toBeGreaterThanOrEqual(lo);
    expect(clock, label + ' 存在窗外出方案').toBeLessThanOrEqual(hi);
  }
}

describe('出发时间窗筛选', () => {
  it('窄窗内三种模式结果都不越界，且非空窗不被误杀', async () => {
    const engine = new SearchEngine();
    await engine.init(new NodeBridge(), dataDir);

    // 06:15–06:25 在三种模式下都有结果，用于确认统一过滤没有过度裁剪。
    for (const mode of MODES) {
      const out = await engine.search('北京南', '上海虹桥', makeOpt(375, 385), DESKTOP_PROFILE, { mode });
      expect(out.journeys.length, mode + ' 窄窗应有结果').toBeGreaterThan(0);
      expectWithinWindow(out, 375, 385, mode);
    }

    // 06:00–06:05：多换乘曾返回 06:18 出发的方案，属窗外出。
    for (const mode of MODES) {
      const out = await engine.search('北京南', '上海虹桥', makeOpt(360, 365), DESKTOP_PROFILE, { mode });
      expectWithinWindow(out, 360, 365, mode);
    }
  }, 300000);

  it('出发时间不限时保留全部方案', async () => {
    const engine = new SearchEngine();
    await engine.init(new NodeBridge(), dataDir);
    const opt = makeOpt(0, 1439);
    opt.anyTime = true;
    for (const mode of MODES) {
      const out = await engine.search('北京南', '上海虹桥', opt, DESKTOP_PROFILE, { mode });
      expect(out.journeys.length, mode + ' 不限出发时间应有结果').toBeGreaterThan(0);
    }
  }, 300000);
});
