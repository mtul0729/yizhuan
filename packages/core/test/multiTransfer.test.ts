/** 多换乘模式：换乘次数下限跟随用户设置，低中转也能出结果。 */
import { describe, expect, it } from 'bun:test';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { NodeBridge } from './nodeBridge';
import { SearchEngine } from '../src/searchEngine';
import { SearchModes } from '../src/searchModes';
import { DESKTOP_PROFILE, SearchOptions } from '../src/types';

const here = path.dirname(fileURLToPath(import.meta.url));
const dataDir = path.resolve(here, '../../../data/base');

function makeOpt(maxTransfers: number): SearchOptions {
  const opt = new SearchOptions();
  opt.maxTransfers = maxTransfers;
  opt.minTransferMinutes = 8;
  opt.topK = 10;
  opt.departEarliest = 0;
  opt.departLatest = 1439;
  opt.anyTime = true;
  return opt;
}

describe('多换乘换乘次数下限', () => {
  it('buildMultiOptions 的 minTransfers 跟随 maxTransfers 而非固定 3', () => {
    for (const mt of [0, 1, 2, 3, 5]) {
      const mo = SearchModes.buildMultiOptions(makeOpt(mt), DESKTOP_PROFILE, 0);
      expect(mo.minTransfers, 'maxTransfers=' + mt).toBe(Math.min(3, mt));
    }
  });

  it('最多中转 2 次 + 多换乘模式能返回方案（回归硬编码 3 导致的 0 条）', async () => {
    const engine = new SearchEngine();
    await engine.init(new NodeBridge(), dataDir);
    const out = await engine.search('北京南', '上海虹桥', makeOpt(2), DESKTOP_PROFILE, { mode: 'multi' });
    expect(out.journeys.length, '多换乘在低中转下应有结果').toBeGreaterThan(0);
    for (const j of out.journeys) {
      expect(j.transferCount(), '不应超过用户设定的 2 次中转').toBeLessThanOrEqual(2);
    }
  }, 180000);

  it('固定状态预算下重复执行结果一致，并显式标记截断', async () => {
    const engine = new SearchEngine();
    await engine.init(new NodeBridge(), dataDir);
    const profile = { ...DESKTOP_PROFILE, multiStateBudget: 300_000 };
    const first = await engine.search('北京南', '上海虹桥', makeOpt(3), profile, { mode: 'multi' });
    const second = await engine.search('北京南', '上海虹桥', makeOpt(3), profile, { mode: 'multi' });

    expect(first.truncated, '达到状态预算应标记截断').toBe(true);
    expect(first.stats, '截断原因应出现在结果文案中').toContain('状态上限');
    expect(second.stats, '同一预算的展开计数应一致').toBe(first.stats);
    expect(second.journeys.map((j) => j.signature())).toEqual(first.journeys.map((j) => j.signature()));
  }, 180000);
});
