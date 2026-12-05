/** 到达时间上限筛选：三模式统一生效 + 隔天到达按次日钟点比较。 */
import { describe, expect, it } from 'bun:test';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { NodeBridge } from './nodeBridge';
import { SearchEngine } from '../src/searchEngine';
import { PRODUCT_MAX_TRANSFERS } from '../src/searchRequest';
import { DESKTOP_PROFILE, SearchOptions } from '../src/types';
import type { SearchMode } from '../src/index';

const here = path.dirname(fileURLToPath(import.meta.url));
const dataDir = path.resolve(here, '../../../data/base');

function makeOpt(arriveLatest: number): SearchOptions {
  const opt = new SearchOptions();
  opt.maxTransfers = PRODUCT_MAX_TRANSFERS;
  opt.minTransferMinutes = 3;
  opt.topK = 20;
  opt.departEarliest = 0;
  opt.departLatest = 1439;
  opt.arriveEarliest = 0;
  opt.arriveLatest = arriveLatest;
  opt.maxArrivalDays = 4;
  opt.anyTime = true;
  return opt;
}

function clockOf(abs: number): number {
  return ((abs % 1440) + 1440) % 1440;
}

describe('到达时间上限筛选', () => {
  it('三种模式都按到达钟点过滤（22:00 前，高铁线路）', async () => {
    const engine = new SearchEngine();
    await engine.init(new NodeBridge(), dataDir);
    for (const mode of ['normal', 'multi', 'split'] as SearchMode[]) {
      const out = await engine.search('北京南', '上海虹桥', makeOpt(22 * 60), DESKTOP_PROFILE, { mode });
      expect(out.journeys.length, mode + ' 应有结果').toBeGreaterThan(0);
      for (const j of out.journeys) {
        expect(clockOf(j.arrival), mode + ' 存在超过 22:00 到达的方案').toBeLessThanOrEqual(22 * 60);
      }
      expect(out.text, mode + ' 结果标题应显示到达条件').toContain('到达 22:00 前');
    }
  }, 180000);

  it('隔天凌晨到达按次日钟点保留，不当成当天超时', async () => {
    const engine = new SearchEngine();
    await engine.init(new NodeBridge(), dataDir);
    const out = await engine.search('博克图', '石家庄', makeOpt(8 * 60), DESKTOP_PROFILE, { mode: 'normal' });
    const nextDay = out.journeys.filter((j) => j.arrival >= 1440);
    expect(nextDay.length, '应存在隔天到达的方案').toBeGreaterThan(0);
    for (const j of nextDay) {
      expect(clockOf(j.arrival)).toBeLessThanOrEqual(8 * 60);
    }
  }, 180000);

  it('不设置上限时保持全部到达时间（默认 23:59）', async () => {
    const engine = new SearchEngine();
    await engine.init(new NodeBridge(), dataDir);
    const out = await engine.search('博克图', '石家庄', makeOpt(1439), DESKTOP_PROFILE, { mode: 'normal' });
    expect(out.journeys.length).toBeGreaterThan(0);
    expect(out.text).not.toContain('到达 23:59 前');
  }, 180000);

  it('勾选次日：只保留次日到达的方案，当天到达被排除', async () => {
    const engine = new SearchEngine();
    await engine.init(new NodeBridge(), dataDir);
    // 北京南→上海虹桥存在大量当天到达方案，勾选次日应全部排除。
    const opt = makeOpt(23 * 60);
    opt.arriveNextDay = true;
    const sameDay = await engine.search('北京南', '上海虹桥', opt, DESKTOP_PROFILE, { mode: 'normal' });
    expect(sameDay.journeys.length, '勾选次日仍应保留次日到达的方案').toBeGreaterThan(0);
    for (const j of sameDay.journeys) {
      expect(j.arrivalDayOffset(), '勾选次日后到达日必须是次日').toBe(1);
    }

    // 博克图→石家庄存在次日凌晨到达方案，勾选次日仍应命中并按次日钟点限制。
    const opt2 = makeOpt(8 * 60);
    opt2.arriveNextDay = true;
    const crossDay = await engine.search('博克图', '石家庄', opt2, DESKTOP_PROFILE, { mode: 'normal' });
    expect(crossDay.journeys.length, '次日 08:00 前应有方案').toBeGreaterThan(0);
    for (const j of crossDay.journeys) {
      expect(j.arrivalDayOffset(), '勾选次日后到达日必须是次日').toBe(1);
      expect(clockOf(j.arrival)).toBeLessThanOrEqual(8 * 60);
    }
    expect(crossDay.text, '结果标题应显示次日').toContain('到达 次日 08:00 前');
  }, 180000);

  it('最晚到达仅限出发当天或次日，第 3 天及以后到达被排除', async () => {
    const engine = new SearchEngine();
    await engine.init(new NodeBridge(), dataDir);
    // 昆明→哈尔滨存在到达日偏移 ≥2 的长途方案；设置到达上限触发筛选。
    const opt = makeOpt(23 * 60);
    opt.maxArrivalDays = 5;
    const out = await engine.search('昆明', '哈尔滨', opt, DESKTOP_PROFILE, { mode: 'normal' });
    expect(out.journeys.length).toBeGreaterThan(0);
    for (const j of out.journeys) {
      expect(j.arrivalDayOffset(), '不应出现第 3 天及以后到达的方案').toBeLessThanOrEqual(1);
    }
  }, 180000);

  it('勾选当天：只保留出发当天到达的方案，次日到达被排除', async () => {
    const engine = new SearchEngine();
    await engine.init(new NodeBridge(), dataDir);
    const opt = makeOpt(23 * 60);
    opt.arriveSameDay = true;
    const out = await engine.search('北京南', '上海虹桥', opt, DESKTOP_PROFILE, { mode: 'normal' });
    expect(out.journeys.length, '勾选当天仍应保留当天到达的方案').toBeGreaterThan(0);
    for (const j of out.journeys) {
      expect(j.arrivalDayOffset(), '勾选当天后到达日必须是出发当天').toBe(0);
    }
    expect(out.text, '结果标题应显示当天').toContain('到达 当天 23:00 前');

    const opt2 = makeOpt(8 * 60);
    opt2.arriveSameDay = true;
    const crossDay = await engine.search('博克图', '石家庄', opt2, DESKTOP_PROFILE, { mode: 'normal' });
    expect(crossDay.journeys.length, '只有次日到达的线路应被排除').toBe(0);
  }, 180000);
});
