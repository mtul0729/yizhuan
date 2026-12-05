import { describe, expect, it } from 'bun:test';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { normalizeLeftTicketPath } from '../server/online/endpoints';
import { createOnlineEnhancer } from '../server/online/enhancer';
import { parseTicketPayload, parseTicketRow } from '../server/online/leftTicket';
import {
  parseTicketPricePayload,
  parsePriceValue,
} from '../server/online/price';
import { parsePunctualityValue } from '../server/online/punctuality';
import { parseSeatDiscounts } from '../server/online/seatCodes';
import { parseStationNameScript } from '../server/online/stationCodes';
import {
  ONLINE_BATCH_MAX_SEGMENTS,
  parseOnlineBatchPayload,
  parseOnlineQuery,
  type FetchLike,
} from '../server/online/types';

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
const ticketPayload = JSON.parse(ticketJson) as unknown;

interface Call {
  url: string;
  init?: RequestInit;
}

function headerValue(init: RequestInit | undefined, name: string): string {
  return new Headers(init?.headers).get(name) || '';
}

describe('12306 样本契约', () => {
  it('解析站名表与电报码', () => {
    const table = parseStationNameScript(stationScript);
    expect(table.get('北京南')).toBe('VNP');
    expect(table.get('上海虹桥')).toBe('AOH');
    expect(table.get('北京')).toBe('BJP');
    expect(table.size).toBe(5);
  });

  it('按字段下标解析指定车次余票', () => {
    const parsed = parseTicketPayload(ticketPayload, 'G531');
    expect(parsed).not.toBeNull();
    expect(parsed?.trainNo).toBe('240000G53106');
    expect(parsed?.fromCode).toBe('VNP');
    expect(parsed?.toCode).toBe('AOH');
    expect(parsed?.fromStationNo).toBe('01');
    expect(parsed?.toStationNo).toBe('13');
    expect(parsed?.seatTypes).toBe('9MOO');
    expect(parsed?.exchange).toBe(false);
    expect(parsed?.discounts).toEqual([
      { seat: '商务座', discount: 6.3 },
      { seat: '一等座', discount: 6.6 },
      { seat: '二等座', discount: 6.3 },
      { seat: '无座', discount: 6.3 },
    ]);
    expect(parsed?.seats).toEqual([
      { seat: '无座', count: '无' },
      { seat: '二等座', count: '有' },
      { seat: '一等座', count: '无' },
      { seat: '商务座', count: '3' },
    ]);
    expect(parseTicketPayload(ticketPayload, 'G1')).toBeNull();
  });

  it('识别可积分兑换标志与折扣串', () => {
    expect(parseSeatDiscounts('90063M0066O0063W0063')).toEqual([
      { seat: '商务座', discount: 6.3 },
      { seat: '一等座', discount: 6.6 },
      { seat: '二等座', discount: 6.3 },
      { seat: '无座', discount: 6.3 },
    ]);
    expect(parseSeatDiscounts('90100M0100')).toEqual([]);

    const row = (JSON.parse(ticketJson) as { data: { result: string[] } })
      .data.result[0]
      .split('|');
    row[36] = '1';
    expect(parseTicketRow(row.join('|'))?.exchange).toBe(true);
  });

  it('短行和空行不会越界', () => {
    expect(parseTicketRow('a|b|c')).toBeNull();
    expect(parseTicketPayload({ data: { result: ['x|y'] } }, 'G531')).toBeNull();
  });

  it('解析成人票价，兼容元与角两种写法', () => {
    expect(parsePriceValue('¥1744.0')).toBe(1744);
    expect(parsePriceValue('163.5')).toBe(163.5);
    expect(parsePriceValue('17440')).toBe(1744);
    expect(parsePriceValue('¥0.0')).toBeUndefined();
    expect(parseTicketPricePayload(JSON.parse(priceJson))).toEqual([
      { seat: '商务座', price: 1744 },
      { seat: '无座', price: 498 },
      { seat: '一等座', price: 836 },
      { seat: '二等座', price: 498 },
    ]);
  });

  it('余票路径只接受 leftTicket/queryX', () => {
    expect(normalizeLeftTicketPath('leftTicket/queryZ')).toBe('leftTicket/queryZ');
    expect(normalizeLeftTicketPath('/leftTicket/queryG')).toBe('leftTicket/queryG');
    expect(normalizeLeftTicketPath('https://evil.example/query')).toBe(
      'leftTicket/queryG',
    );
  });

  it('识别正点、晚点与未知返回', () => {
    expect(parsePunctualityValue('正点')).toEqual({
      status: 'ok',
      delayMinutes: 0,
    });
    expect(parsePunctualityValue('晚点 12 分钟')).toEqual({
      status: 'ok',
      delayMinutes: 12,
    });
    expect(parsePunctualityValue({ delayMinutes: 5 })).toEqual({
      status: 'ok',
      delayMinutes: 5,
    });
    expect(
      parsePunctualityValue('预计G809次列车，北京南站出发时间为17:31'),
    ).toEqual({
      status: 'ok',
      expectedTime: '17:31',
      expectedKind: 'depart',
      estimated: true,
    });
    expect(parsePunctualityValue('G531次列车，北京南站出发时间为06:08')).toEqual({
      status: 'ok',
      expectedTime: '06:08',
      expectedKind: 'depart',
      estimated: false,
    });
    const missing = parsePunctualityValue('未查询到该车次。');
    expect(missing.status).toBe('unavailable');
    expect(missing.message).toContain('未查询到');
    const failed = parsePunctualityValue('查询失败！');
    expect(failed.status).toBe('unavailable');
    expect(failed.message).toContain('未查询到');
  });
});

describe('在线查询参数', () => {
  it('接受完整参数', () => {
    const parsed = parseOnlineQuery(
      new URLSearchParams({
        train: 'G1',
        date: '2026-12-05',
        from: '北京南',
        to: '上海虹桥',
      }),
    );
    expect(parsed).toEqual({
      ok: true,
      query: {
        train: 'G1',
        date: '2026-12-05',
        from: '北京南',
        to: '上海虹桥',
      },
    });
  });

  it('拒绝非法车次、日期和缺失站点', () => {
    const badTrain = parseOnlineQuery(
      new URLSearchParams({ train: 'G1;drop', date: '2026-12-05', from: 'a', to: 'b' }),
    );
    expect(badTrain.ok).toBe(false);

    const badDate = parseOnlineQuery(
      new URLSearchParams({ train: 'G1', date: '2026-02-30', from: 'a', to: 'b' }),
    );
    expect(badDate.ok).toBe(false);

    const missing = parseOnlineQuery(
      new URLSearchParams({ train: 'G1', date: '2026-12-05', from: 'a' }),
    );
    expect(missing.ok).toBe(false);
  });

  it('批量请求按输入顺序去重', () => {
    const first = {
      train: 'G531',
      date: '2026-12-05',
      from: '北京南',
      to: '上海虹桥',
    };
    const second = {
      train: 'D8803',
      date: '2026-12-08',
      from: '哈密',
      to: '乌鲁木齐',
    };
    const parsed = parseOnlineBatchPayload({
      segments: [first, { ...first }, second],
    });
    expect(parsed).toEqual({ ok: true, queries: [first, second] });
  });

  it('批量请求拒绝空数组、超限与非法段', () => {
    expect(parseOnlineBatchPayload({ segments: [] }).ok).toBe(false);
    expect(
      parseOnlineBatchPayload({
        segments: Array.from({ length: ONLINE_BATCH_MAX_SEGMENTS + 1 }, () => ({
          train: 'G1',
          date: '2026-12-05',
          from: '北京南',
          to: '上海虹桥',
        })),
      }).ok,
    ).toBe(false);
    expect(
      parseOnlineBatchPayload({
        segments: [{ train: 'G1', date: 'bad', from: '北京南', to: '上海虹桥' }],
      }),
    ).toEqual({ ok: false, error: 'segments[0]: date 需要 YYYY-MM-DD' });
    expect(
      parseOnlineBatchPayload({
        segments: [{ train: 'G1', date: '2026-12-05', from: '北京南' }],
      }),
    ).toEqual({ ok: false, error: 'segments[0]: to 需要字符串' });
  });
});

describe('在线增强编排', () => {
  function memoryStore() {
    const values = new Map<string, unknown>();
    return {
      get(namespace: string, key: string): unknown | null {
        return values.get(namespace + '\t' + key) ?? null;
      },
      set(namespace: string, key: string, value: unknown): void {
        values.set(namespace + '\t' + key, value);
      },
      delete(namespace: string, key: string): void {
        values.delete(namespace + '\t' + key);
      },
    };
  }

  function replayFetch(counter: { calls: number; prices: number }): FetchLike {
    return async (input) => {
      const url = String(input);
      counter.calls += 1;
      if (url.includes('station_name.js')) return new Response(stationScript);
      if (url.includes('/leftTicket/init')) {
        return new Response(initHtml, {
          headers: { 'set-cookie': 'JSESSIONID=test-cookie; Path=/otn' },
        });
      }
      if (url.includes('/leftTicket/queryG')) return new Response(ticketJson);
      if (url.includes('queryTicketPrice')) {
        counter.prices += 1;
        return new Response(priceJson);
      }
      return new Response(statusJson);
    };
  }

  it('串联站名、会话、余票与正晚点，且输出不含 Cookie', async () => {
    const calls: Call[] = [];
    const fetchImpl: FetchLike = async (input, init) => {
      const url = String(input);
      calls.push({ url, init });
      if (url.includes('station_name.js')) return new Response(stationScript);
      if (url.includes('/leftTicket/init')) {
        return new Response(initHtml, {
          headers: {
            'set-cookie': 'JSESSIONID=test-cookie; Path=/otn; HttpOnly',
          },
        });
      }
      if (url.includes('/leftTicket/queryG')) {
        expect(headerValue(init, 'cookie')).toContain('JSESSIONID=test-cookie');
        expect(headerValue(init, 'referer')).toContain('leftTicket/init');
        return new Response(ticketJson);
      }
      if (url.includes('queryTicketPrice')) {
        const params = new URL(url).searchParams;
        expect(params.get('train_no')).toBe('240000G53106');
        expect(params.get('from_station_no')).toBe('01');
        expect(params.get('to_station_no')).toBe('13');
        expect(params.get('seat_types')).toBe('9MOO');
        expect(params.get('train_date')).toBe('2026-12-05');
        expect(headerValue(init, 'cookie')).toContain('JSESSIONID=test-cookie');
        return new Response(priceJson);
      }
      if (url.includes('/zwdch/query')) {
        expect(headerValue(init, 'cookie')).toBe('');
        const body = new URLSearchParams(String(init?.body));
        expect(body.get('cc')).toBe('G531');
        expect(body.get('cz')).toBe('北京南');
        expect(body.get('cxlx')).toBe('1');
        return new Response(statusJson);
      }
      return new Response('not found', { status: 404 });
    };

    const enhancer = createOnlineEnhancer({
      fetchImpl,
      minIntervalMs: 0,
      cacheTtlMs: 60_000,
    });
    const query = {
      train: 'G531',
      date: '2026-12-05',
      from: '北京南',
      to: '上海虹桥',
    };
    const result = await enhancer.query(query);

    expect(result.availability.status).toBe('ok');
    expect(result.availability.items.length).toBe(4);
    expect(result.availability.items.map((item) => item.price)).toEqual([
      498,
      498,
      836,
      1744,
    ]);
    expect(result.availability.items.map((item) => item.discount)).toEqual([
      6.3,
      6.3,
      6.6,
      6.3,
    ]);
    expect(result.availability.exchange).toBe(false);
    expect(result.punctuality.status).toBe('ok');
    expect(result.punctuality.expectedTime).toBe('06:08');
    expect(result.punctuality.expectedKind).toBe('depart');
    expect(result.punctuality.estimated).toBe(true);
    expect(result.warnings).toEqual([]);
    expect(JSON.stringify(result)).not.toContain('JSESSIONID');
    expect(JSON.stringify(result)).not.toContain('test-cookie');
    expect(calls.length).toBe(5);

    const cached = await enhancer.query(query);
    expect(cached).toBe(result);
    expect(calls.length).toBe(5);
  });

  it('票价失败时保留余票，只降级票价', async () => {
    const enhancer = createOnlineEnhancer({
      fetchImpl: async (input) => {
        const url = String(input);
        if (url.includes('station_name.js')) return new Response(stationScript);
        if (url.includes('/leftTicket/init')) {
          return new Response(initHtml, {
            headers: { 'set-cookie': 'JSESSIONID=test-cookie; Path=/otn' },
          });
        }
        if (url.includes('/leftTicket/queryG')) return new Response(ticketJson);
        if (url.includes('queryTicketPrice')) {
          return new Response('upstream error', { status: 502 });
        }
        return new Response(statusJson);
      },
      minIntervalMs: 0,
    });
    const result = await enhancer.query({
      train: 'G531',
      date: '2026-12-05',
      from: '北京南',
      to: '上海虹桥',
    });
    expect(result.availability.status).toBe('ok');
    expect(result.availability.items.length).toBe(4);
    expect(result.availability.items.every((item) => item.price === undefined)).toBe(true);
    expect(result.warnings.join('；')).toContain('票价未查询');
  });

  it('持久缓存命中后，新实例不再请求上游', async () => {
    const store = memoryStore();
    const counter = { calls: 0, prices: 0 };
    const query = {
      train: 'G531',
      date: '2026-12-05',
      from: '北京南',
      to: '上海虹桥',
    };
    const first = createOnlineEnhancer({
      fetchImpl: replayFetch(counter),
      cacheStore: store,
      minIntervalMs: 0,
    });
    const result = await first.query(query);
    expect(counter.calls).toBe(5);
    expect(counter.prices).toBe(1);

    const second = createOnlineEnhancer({
      fetchImpl: async () => {
        throw new Error('不应联网');
      },
      cacheStore: store,
      minIntervalMs: 0,
    });
    expect(await second.query(query)).toEqual(result);
    expect(counter.calls).toBe(5);
  });

  it('整条结果过期后仍复用票价缓存', async () => {
    const store = memoryStore();
    const counter = { calls: 0, prices: 0 };
    const query = {
      train: 'G531',
      date: '2026-12-05',
      from: '北京南',
      to: '上海虹桥',
    };
    const first = createOnlineEnhancer({
      fetchImpl: replayFetch(counter),
      cacheStore: store,
      minIntervalMs: 0,
    });
    await first.query(query);
    expect(counter.prices).toBe(1);

    store.delete('online-result', 'G531\t2026-12-05\t北京南\t上海虹桥');
    const second = createOnlineEnhancer({
      fetchImpl: replayFetch(counter),
      cacheStore: store,
      minIntervalMs: 0,
    });
    const refreshed = await second.query(query);
    expect(refreshed.availability.status).toBe('ok');
    expect(counter.prices).toBe(1);
  });

  it('上游失败时整体降级而不抛出', async () => {
    const enhancer = createOnlineEnhancer({
      fetchImpl: async () => {
        throw new Error('fetch failed');
      },
      minIntervalMs: 0,
    });
    const result = await enhancer.query({
      train: 'G1',
      date: '2026-12-05',
      from: '北京南',
      to: '上海虹桥',
    });
    expect(result.availability.status).toBe('unavailable');
    expect(result.availability.reason).toBe('error');
    expect(result.availability.message).toContain('fetch failed');
    expect(result.punctuality.status).toBe('unavailable');
  });

  it('12306 正常返回但没有该车次时标记为查无此车', async () => {
    const enhancer = createOnlineEnhancer({
      fetchImpl: async (input) => {
        const url = String(input);
        if (url.includes('station_name.js')) return new Response(stationScript);
        if (url.includes('/leftTicket/init')) {
          return new Response(initHtml, {
            headers: { 'set-cookie': 'JSESSIONID=test-cookie; Path=/otn' },
          });
        }
        if (url.includes('/leftTicket/queryG')) {
          return new Response(JSON.stringify({ data: { result: [] } }));
        }
        return new Response(statusJson);
      },
      minIntervalMs: 0,
    });
    const result = await enhancer.query({
      train: 'G531',
      date: '2026-12-05',
      from: '北京南',
      to: '上海虹桥',
    });
    expect(result.availability.status).toBe('unavailable');
    expect(result.availability.reason).toBe('notFound');
    expect(result.availability.message).toContain('该日期未查到');
    expect(result.punctuality.status).toBe('ok');
    expect(result.punctuality.expectedTime).toBe('06:08');
  });

  it('直达售罄时按停站切分并返回车内换座方案', async () => {
    const enhancer = createOnlineEnhancer({
      fetchImpl: async (input) => {
        const url = String(input);
        if (url.includes('station_name.js')) return new Response(stationScript);
        if (url.includes('/leftTicket/init')) {
          return new Response(initHtml, {
            headers: { 'set-cookie': 'JSESSIONID=test-cookie; Path=/otn' },
          });
        }
        if (url.includes('queryTicketPrice')) return new Response(priceJson);
        if (url.includes('/leftTicket/query')) return new Response(ticketJson);
        return new Response(statusJson);
      },
      minIntervalMs: 0,
      stopsFor: async () => [
        { station: '北京南', dayOffset: 0 },
        { station: '郑州', dayOffset: 0 },
        { station: '上海虹桥', dayOffset: 0 },
      ],
    });
    const result = await enhancer.seatChange({
      train: 'G531',
      date: '2026-12-05',
      from: '北京南',
      to: '上海虹桥',
    });
    expect(result.status).toBe('ok');
    expect(result.options).toHaveLength(1);
    expect(result.options[0].changeStation).toBe('郑州');
    expect(result.options[0].segments).toHaveLength(2);
    expect(result.options[0].segments[0].availability.status).toBe('ok');
    expect(result.options[0].segments[1].availability.status).toBe('ok');
    expect(result.options[0].totalPrice).toBeGreaterThan(0);
  });

  it('跨零点时第二段按切分站发车日查询', async () => {
    const ticketDates: string[] = [];
    const enhancer = createOnlineEnhancer({
      fetchImpl: async (input) => {
        const url = String(input);
        if (url.includes('station_name.js')) return new Response(stationScript);
        if (url.includes('/leftTicket/init')) {
          return new Response(initHtml, {
            headers: { 'set-cookie': 'JSESSIONID=test-cookie; Path=/otn' },
          });
        }
        if (url.includes('queryTicketPrice')) return new Response(priceJson);
        if (url.includes('/leftTicket/query')) {
          ticketDates.push(
            new URL(url).searchParams.get('leftTicketDTO.train_date') || '',
          );
          return new Response(ticketJson);
        }
        return new Response(statusJson);
      },
      minIntervalMs: 0,
      stopsFor: async () => [
        { station: '北京南', dayOffset: 0 },
        { station: '郑州', dayOffset: 1 },
        { station: '上海虹桥', dayOffset: 1 },
      ],
    });
    const result = await enhancer.seatChange({
      train: 'G531',
      date: '2026-12-05',
      from: '北京南',
      to: '上海虹桥',
    });
    expect(result.status).toBe('ok');
    expect(result.options[0]?.segments.map((segment) => segment.date)).toEqual([
      '2026-12-05',
      '2026-12-06',
    ]);
    expect(ticketDates).toEqual(['2026-12-05', '2026-12-06']);
  });

  it('上车站已跨日时，切分站日期以本次上车日为基准', async () => {
    const ticketDates: string[] = [];
    const enhancer = createOnlineEnhancer({
      fetchImpl: async (input) => {
        const url = String(input);
        if (url.includes('station_name.js')) return new Response(stationScript);
        if (url.includes('/leftTicket/init')) {
          return new Response(initHtml, {
            headers: { 'set-cookie': 'JSESSIONID=test-cookie; Path=/otn' },
          });
        }
        if (url.includes('queryTicketPrice')) return new Response(priceJson);
        if (url.includes('/leftTicket/query')) {
          ticketDates.push(
            new URL(url).searchParams.get('leftTicketDTO.train_date') || '',
          );
          return new Response(ticketJson);
        }
        return new Response(statusJson);
      },
      minIntervalMs: 0,
      stopsFor: async () => [
        { station: '北京南', dayOffset: 1 },
        { station: '郑州', dayOffset: 1 },
        { station: '上海虹桥', dayOffset: 1 },
      ],
    });
    const result = await enhancer.seatChange({
      train: 'G531',
      date: '2026-12-06',
      from: '北京南',
      to: '上海虹桥',
    });
    expect(result.status).toBe('ok');
    expect(result.options[0]?.segments.map((segment) => segment.date)).toEqual([
      '2026-12-06',
      '2026-12-06',
    ]);
    expect(ticketDates).toEqual(['2026-12-06', '2026-12-06']);
  });

  it('分段没有同时有票时返回空方案而不是失败', async () => {
    const soldOut = JSON.parse(ticketJson) as { data: { result: string[] } };
    const row = soldOut.data.result[0].split('|');
    row[30] = '无';
    row[26] = '无';
    row[32] = '无';
    soldOut.data.result[0] = row.join('|');
    const enhancer = createOnlineEnhancer({
      fetchImpl: async (input) => {
        const url = String(input);
        if (url.includes('station_name.js')) return new Response(stationScript);
        if (url.includes('/leftTicket/init')) {
          return new Response(initHtml, {
            headers: { 'set-cookie': 'JSESSIONID=test-cookie; Path=/otn' },
          });
        }
        if (url.includes('/leftTicket/query')) {
          return new Response(JSON.stringify(soldOut));
        }
        return new Response(statusJson);
      },
      minIntervalMs: 0,
      stopsFor: async () => [
        { station: '北京南', dayOffset: 0 },
        { station: '郑州', dayOffset: 0 },
        { station: '上海虹桥', dayOffset: 0 },
      ],
    });
    const result = await enhancer.seatChange({
      train: 'G531',
      date: '2026-12-05',
      from: '北京南',
      to: '上海虹桥',
    });
    expect(result.status).toBe('ok');
    expect(result.options).toHaveLength(0);
    expect(result.message).toContain('没有找到');
  });

  it('没有中途停站时不发起余票请求', async () => {
    let ticketCalls = 0;
    const enhancer = createOnlineEnhancer({
      fetchImpl: async (input) => {
        if (String(input).includes('leftTicket/query')) ticketCalls++;
        return new Response(stationScript);
      },
      minIntervalMs: 0,
      stopsFor: async () => [
        { station: '北京南', dayOffset: 0 },
        { station: '上海虹桥', dayOffset: 0 },
      ],
    });
    const result = await enhancer.seatChange({
      train: 'G531',
      date: '2026-12-05',
      from: '北京南',
      to: '上海虹桥',
    });
    expect(result.status).toBe('unavailable');
    expect(result.message).toContain('没有可切分');
    expect(ticketCalls).toBe(0);
  });

  it('分段查询全部失败时标记为不可用', async () => {
    const enhancer = createOnlineEnhancer({
      fetchImpl: async () => {
        throw new Error('fetch failed');
      },
      minIntervalMs: 0,
      stopsFor: async () => [
        { station: '北京南', dayOffset: 0 },
        { station: '郑州', dayOffset: 0 },
        { station: '上海虹桥', dayOffset: 0 },
      ],
    });
    const result = await enhancer.seatChange({
      train: 'G531',
      date: '2026-12-05',
      from: '北京南',
      to: '上海虹桥',
    });
    expect(result.status).toBe('unavailable');
    expect(result.message).toContain('查询失败');
    expect(result.options).toHaveLength(0);
  });

  it('接口切换路径时记录警告并重试一次', async () => {
    const calls: string[] = [];
    const fetchImpl: FetchLike = async (input) => {
      const url = String(input);
      calls.push(url);
      if (url.includes('station_name.js')) return new Response(stationScript);
      if (url.includes('/leftTicket/init')) {
        return new Response(initHtml, {
          headers: { 'set-cookie': 'JSESSIONID=switch-cookie; Path=/otn' },
        });
      }
      if (url.includes('/leftTicket/queryG')) {
        return new Response('{"c_url":"leftTicket/queryZ"}', {
          status: 302,
          headers: {
            location:
              'https://kyfw.12306.cn/otn/leftTicket/queryZ?leftTicketDTO.train_date=2026-12-05',
          },
        });
      }
      if (url.includes('/leftTicket/queryZ')) return new Response(ticketJson);
      if (url.includes('/zwdch/query')) return new Response(statusJson);
      return new Response('not found', { status: 404 });
    };
    const enhancer = createOnlineEnhancer({ fetchImpl, minIntervalMs: 0 });
    const result = await enhancer.query({
      train: 'G531',
      date: '2026-12-05',
      from: '北京南',
      to: '上海虹桥',
    });
    expect(result.availability.status).toBe('ok');
    expect(result.warnings[0]).toContain('leftTicket/queryZ');
    expect(calls.some((url) => url.includes('/leftTicket/queryZ'))).toBe(true);
  });
});
