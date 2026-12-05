/** 行程级约束：必经站、限定换乘站、卧铺排除、到达日上限，在多换乘 / 拆段两模式统一生效。 */
import { describe, expect, it } from 'bun:test';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { NodeBridge } from './nodeBridge';
import { SearchEngine } from '../src/searchEngine';
import { SeatRules } from '../src/seatRules';
import { DESKTOP_PROFILE, SearchOptions, type Journey } from '../src/types';

const here = path.dirname(fileURLToPath(import.meta.url));
const dataDir = path.resolve(here, '../../../data/base');

function makeOptions(maxTransfers: number): SearchOptions {
  const opt = new SearchOptions();
  opt.maxTransfers = maxTransfers;
  opt.minTransferMinutes = 8;
  opt.topK = 20;
  opt.anyTime = true;
  return opt;
}

async function makeEngine(): Promise<SearchEngine> {
  const engine = new SearchEngine();
  await engine.init(new NodeBridge(), dataDir);
  return engine;
}

function visits(j: Journey, stationId: number): boolean {
  for (let i = 0; i < j.sequence.length; i++) {
    const item = j.sequence[i];
    if (item.fromStation === stationId || item.toStation === stationId) return true;
  }
  return false;
}

/** 换乘站判定与产品语义一致：首次上车不受限，之后每次换乘至少一端在集合内。 */
function transfersWithin(j: Journey, allowed: Set<number>): boolean {
  for (let i = 1; i < j.legs.length; i++) {
    if (!allowed.has(j.legs[i - 1].toStation) && !allowed.has(j.legs[i].fromStation)) return false;
  }
  return true;
}

describe('多换乘的行程约束', () => {
  it('必经站：结果全部经过指定站', async () => {
    const engine = await makeEngine();
    const jinanWest = engine.resolveStation('济南西');
    const opt = makeOptions(3);
    opt.mustPassStations = [jinanWest];

    const out = await engine.search('北京南', '上海虹桥', opt, DESKTOP_PROFILE, { mode: 'multi' });

    expect(out.journeys.length, '应通过济南西找到方案').toBeGreaterThan(0);
    for (const j of out.journeys) {
      expect(visits(j, jinanWest), '方案未经过必经站：' + j.legs.map((l) => l.code).join('/')).toBe(true);
    }
  }, 180000);

  it('限定换乘站：换乘只发生在指定站', async () => {
    const engine = await makeEngine();
    const jinanWest = engine.resolveStation('济南西');
    const allowed = new Set([jinanWest]);
    const opt = makeOptions(1);
    opt.restrictTransfers = true;
    opt.transferStations = allowed;

    const out = await engine.search('北京南', '上海虹桥', opt, DESKTOP_PROFILE, { mode: 'multi' });

    expect(out.journeys.length, '限定济南西换乘应能找到方案').toBeGreaterThan(0);
    for (const j of out.journeys) {
      expect(j.transferCount(), '最多中转 1 次').toBeLessThanOrEqual(1);
      expect(
        transfersWithin(j, allowed),
        '出现集合外换乘：' + j.legs.map((l) => l.code).join('/'),
      ).toBe(true);
    }
  }, 180000);

  it('卧铺排除：不返回全卧铺车次', async () => {
    const engine = await makeEngine();
    const rules = await SeatRules.load(new NodeBridge(), dataDir);

    const baseline = await engine.search('北京', '哈尔滨', makeOptions(0), DESKTOP_PROFILE, { mode: 'multi' });
    expect(
      baseline.journeys.some((j) => j.legs.some((l) => rules.isAllSleeper(l.code))),
      '基线应包含全卧铺车次，否则用例失去意义',
    ).toBe(true);

    const opt = makeOptions(0);
    opt.excludeNoHardSeat = true;
    const filtered = await engine.search('北京', '哈尔滨', opt, DESKTOP_PROFILE, { mode: 'multi' });

    expect(filtered.journeys.length, '排除全卧铺后仍应有非全卧铺方案').toBeGreaterThan(0);
    for (const j of filtered.journeys) {
      for (const leg of j.legs) {
        expect(rules.isAllSleeper(leg.code), '不应出现全卧铺车次 ' + leg.code).toBe(false);
      }
    }
  }, 180000);

  it('到达日上限：按用户设置截断跨日方案', async () => {
    const engine = await makeEngine();
    const noNextDay = makeOptions(0);
    noNextDay.maxArrivalDays = 0;
    const zero = await engine.search('北京', '哈尔滨', noNextDay, DESKTOP_PROFILE, { mode: 'multi' });
    expect(zero.journeys.length, '上限 0 天仍应保留当天到达的方案').toBeGreaterThan(0);
    for (const j of zero.journeys) {
      expect(Math.floor(j.arrival / 1440), '上限 0 天不应出现跨日方案：' + j.legs.map((l) => l.code).join('/')).toBe(0);
    }

    const oneDay = makeOptions(0);
    oneDay.maxArrivalDays = 1;
    const one = await engine.search('北京', '哈尔滨', oneDay, DESKTOP_PROFILE, { mode: 'multi' });
    expect(one.journeys.length, '放宽到 1 天应恢复次日到达方案').toBeGreaterThan(0);
    for (const j of one.journeys) {
      expect(Math.floor(j.arrival / 1440), '到达日超过上限：' + j.legs.map((l) => l.code).join('/')).toBeLessThanOrEqual(1);
    }
    expect(one.journeys.some((j) => Math.floor(j.arrival / 1440) === 1), '应存在次日到达方案').toBe(true);
  }, 180000);
});

describe('拆段的行程约束', () => {
  it('卧铺排除：基础方案里的全卧铺被替换或删除', async () => {
    const engine = await makeEngine();
    const rules = await SeatRules.load(new NodeBridge(), dataDir);

    const baseline = await engine.search('北京', '哈尔滨', makeOptions(0), DESKTOP_PROFILE, { mode: 'split' });
    expect(
      baseline.journeys.some((j) => j.legs.some((l) => rules.isAllSleeper(l.code))),
      '基线应包含全卧铺车次，否则用例失去意义',
    ).toBe(true);

    const opt = makeOptions(0);
    opt.excludeNoHardSeat = true;
    const filtered = await engine.search('北京', '哈尔滨', opt, DESKTOP_PROFILE, { mode: 'split' });

    expect(filtered.journeys.length, '排除全卧铺后仍应有方案').toBeGreaterThan(0);
    for (const j of filtered.journeys) {
      for (const leg of j.legs) {
        expect(rules.isAllSleeper(leg.code), '拆段结果不应出现全卧铺车次 ' + leg.code).toBe(false);
      }
    }
  }, 180000);

  it('到达日上限：不再固定按 2 天处理', async () => {
    const engine = await makeEngine();
    const sameDay = makeOptions(0);
    sameDay.maxArrivalDays = 0;
    const zero = await engine.search('北京', '哈尔滨', sameDay, DESKTOP_PROFILE, { mode: 'split' });
    expect(zero.journeys.length, '当天到达的高铁方案应保留').toBeGreaterThan(0);
    for (const j of zero.journeys) {
      expect(Math.floor(j.arrival / 1440), '不应返回跨日方案：' + j.legs.map((l) => l.code).join('/')).toBe(0);
    }

    const oneDay = makeOptions(0);
    oneDay.maxArrivalDays = 1;
    const one = await engine.search('北京', '哈尔滨', oneDay, DESKTOP_PROFILE, { mode: 'split' });
    expect(one.journeys.some((j) => Math.floor(j.arrival / 1440) === 1), '放宽到 1 天后应出现次日方案').toBe(true);
    for (const j of one.journeys) {
      expect(Math.floor(j.arrival / 1440)).toBeLessThanOrEqual(1);
    }
  }, 180000);

  it('必经站：基础与替换结果都经过指定站', async () => {
    const engine = await makeEngine();
    const jinanWest = engine.resolveStation('济南西');
    const opt = makeOptions(3);
    opt.mustPassStations = [jinanWest];

    const out = await engine.search('北京南', '上海虹桥', opt, DESKTOP_PROFILE, { mode: 'split' });

    expect(out.journeys.length, '经济南西应能找到拆段方案').toBeGreaterThan(0);
    for (const j of out.journeys) {
      expect(visits(j, jinanWest), '拆段方案未经过必经站：' + j.legs.map((l) => l.code).join('/')).toBe(true);
    }
  }, 180000);

  it('限定换乘站：替换出的换乘不落到集合外', async () => {
    const engine = await makeEngine();
    const jinanWest = engine.resolveStation('济南西');
    const allowed = new Set([jinanWest]);
    const opt = makeOptions(3);
    opt.restrictTransfers = true;
    opt.transferStations = allowed;

    const out = await engine.search('北京南', '上海虹桥', opt, DESKTOP_PROFILE, { mode: 'split' });

    expect(out.journeys.length, '限定济南西换乘应能找到拆段方案').toBeGreaterThan(0);
    expect(
      out.journeys.some((j) => j.transferCount() > 0),
      '应至少产生一条含换乘的拆段结果，否则限定换乘站断言是空的',
    ).toBe(true);
    for (const j of out.journeys) {
      expect(
        transfersWithin(j, allowed),
        '拆段结果出现集合外换乘：' + j.legs.map((l) => l.code).join('/'),
      ).toBe(true);
    }
  }, 180000);
});
