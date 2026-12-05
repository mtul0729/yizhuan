/** 单快照回退：数据日期与查询日期分开，缺当天快照时必须显式提示。 */
import { describe, expect, it } from 'bun:test';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { SearchEngine } from '../src/searchEngine';
import { DESKTOP_PROFILE, SearchOptions } from '../src/types';
import { NodeBridge } from './nodeBridge';

const here = path.dirname(fileURLToPath(import.meta.url));
const dataDir = path.resolve(here, '../../../data/base');

describe('单快照的日期标注', () => {
  it('查询未来日期时回退当前快照，并同时给出两个日期', async () => {
    const engine = new SearchEngine();
    await engine.init(new NodeBridge(), dataDir, { platforms: false });

    const opt = new SearchOptions();
    opt.maxTransfers = 0;
    opt.topK = 5;
    opt.anyTime = true;

    const out = await engine.search(
      '北京南',
      '上海虹桥',
      opt,
      DESKTOP_PROFILE,
      { travelDate: new Date(2026, 11, 5), verifyOnline: false },
    );

    expect(out.journeys.length).toBeGreaterThan(0);
    expect(out.dataAsOf).toBe('2026-11-26');
    expect(out.travelDate).toBe('2026-12-05');
    expect(out.staleNotice).toContain('2026-12-05');
    expect(out.staleNotice).toContain('2026-11-26');
  }, 180000);
});
