import { describe, expect, it } from 'bun:test';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import {
  compareShapes,
  formatContractReport,
  formatDrift,
  runOnlineContract,
  shapeOf,
} from '../server/online/contract';
import type { FetchLike } from '../server/online/types';

function fixture(name: string): string {
  return readFileSync(
    path.join(import.meta.dir, 'fixtures/12306', name),
    'utf8',
  );
}

const stationScript = fixture('station_name.js');
const initHtml = fixture('left_ticket_init.html');
const ticketJson = fixture('left_ticket_query.json');
const priceJson = fixture('left_ticket_price.json');
const statusJson = fixture('train_status.json');

function replayFetch(overrides: { ticket?: string } = {}): FetchLike {
  return async (input, init) => {
    const url = String(input);
    if (url.includes('station_name.js')) return new Response(stationScript);
    if (url.includes('/leftTicket/init')) {
      return new Response(initHtml, {
        headers: { 'set-cookie': 'JSESSIONID=contract-cookie; Path=/otn' },
      });
    }
    if (url.includes('/leftTicket/queryG')) {
      expect(new Headers(init?.headers).get('cookie')).toContain('contract-cookie');
      return new Response(overrides.ticket ?? ticketJson);
    }
    if (url.includes('queryTicketPrice')) return new Response(priceJson);
    if (url.includes('/zwdch/query')) return new Response(statusJson);
    return new Response('not found', { status: 404 });
  };
}

describe('契约字段形态', () => {
  it('按叶子路径与类型列出 JSON 形态', () => {
    const fields = shapeOf({
      code: 0,
      data: { list: [{ id: '1' }, { id: 2, x: null }], empty: [] },
    });
    expect(fields).toEqual([
      { path: 'code', type: 'number' },
      { path: 'data.empty', type: 'array' },
      { path: 'data.list[].id', type: 'number' },
      { path: 'data.list[].id', type: 'string' },
      { path: 'data.list[].x', type: 'null' },
    ]);
  });

  it('忽略新增字段，报告缺失与改型', () => {
    const fixtureShape = shapeOf({
      a: { id: '1', n: 2, tags: [], label: 'x', list: [1] },
      gone: true,
    });
    const liveShape = shapeOf({
      a: { id: 1, n: 3, tags: ['x'], label: null, list: null, extra: 'ignored' },
    });
    expect(compareShapes(fixtureShape, liveShape).map(formatDrift)).toEqual([
      'a.id: type number, fixture has string',
      'a.list[]: missing (fixture has number)',
      'gone: missing (fixture has bool)',
    ]);
  });
});

describe('联网契约检查的回放', () => {
  it('样本全部通过且报告不包含 Cookie', async () => {
    const report = await runOnlineContract({ fetchImpl: replayFetch() });
    expect(report.ok).toBe(true);
    expect(report.checks.map((item) => item.name)).toEqual([
      '站名表',
      '余票初始化',
      '余票查询',
      '票价查询',
      '正晚点',
    ]);
    expect(report.checks[3]?.detail).toContain('商务座 ¥1744');
    expect(report.checks[4]?.detail).toContain('预计 06:08 出发');
    const text = formatContractReport(report);
    expect(text).toContain('结果：通过');
    expect(text).not.toContain('contract-cookie');
    expect(JSON.stringify(report)).not.toContain('contract-cookie');
  });

  it('余票字段改型时报告路径漂移', async () => {
    const changed = JSON.stringify({ data: { result: [{ trainNo: 'x' }] } });
    const report = await runOnlineContract({
      fetchImpl: replayFetch({ ticket: changed }),
    });
    expect(report.ok).toBe(false);
    const ticket = report.checks.find((item) => item.name === '余票查询');
    expect(ticket?.drifts.map(formatDrift)).toEqual([
      'data.result[]: missing (fixture has string)',
    ]);
    expect(ticket?.error).toContain('未找到 G531');
  });
});
