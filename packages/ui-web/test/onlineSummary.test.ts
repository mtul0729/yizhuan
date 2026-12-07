import { describe, expect, it } from 'bun:test';
import type { JourneyLegLine, JourneyView } from '../web/present/journeyText';
import {
  filterAvailableViews,
  hasAvailableSeat,
  JOURNEY_SORT_OPTIONS,
  journeySortDirectionText,
  journeySortLabel,
  legQueries,
  lowestPrice,
  queryKey,
  selectAutoBatch,
  shiftDate,
  sortJourneyViews,
  summarizePlan,
  type JourneySortField,
  type OnlineResponse,
  type PlanOnlineSummary,
} from '../web/components/onlineSummary';

function leg(
  trainCode: string,
  fromStation: string,
  toStation: string,
  departMinutes: number,
): JourneyLegLine {
  return {
    kind: 'leg',
    trainCode,
    serviceDate: '2026-12-05',
    fromStation,
    toStation,
    departMinutes,
    arriveMinutes: departMinutes + 60,
    departText: '08:00',
    arriveText: '09:00',
    durationMinutes: 60,
    durationText: '1小时0分钟',
    fromPlatform: '',
    toPlatform: '',
  };
}

function view(signature: string, legs: JourneyLegLine[]): JourneyView {
  const firstDep = legs[0]?.departMinutes || 0;
  const arrival = legs[legs.length - 1]?.arriveMinutes || firstDep;
  const durationMinutes = arrival - firstDep;
  return {
    index: 1,
    signature,
    header: {
      text: '',
      durationMinutes,
      durationText: '1小时0分钟',
      spanDays: 0,
      transferCount: Math.max(0, legs.length - 1),
      highSpeedLegs: 0,
      cityLegCount: 0,
      rideMinutes: durationMinutes,
      rideText: '1小时0分钟',
    },
    lines: legs,
    firstDep,
    arrival,
    departText: '08:00',
    arriveText: '09:00',
    durationMinutes,
    transferCount: Math.max(0, legs.length - 1),
    highSpeedLegs: 0,
    tight: null,
  };
}

function ok(price?: number, count = '有'): OnlineResponse {
  return {
    availability: {
      status: 'ok',
      items: [{ seat: '二等座', count, price }],
    },
  };
}

describe('在线摘要纯函数', () => {
  it('按 UTC 日期平移并识别可售席别', () => {
    expect(shiftDate('2026-12-31', 1)).toBe('2027-01-01');
    expect(shiftDate('2026-12-05', 3)).toBe('2026-12-08');
    expect(hasAvailableSeat({ seat: '二等座', count: '有' })).toBe(true);
    expect(hasAvailableSeat({ seat: '二等座', count: '12' })).toBe(true);
    expect(hasAvailableSeat({ seat: '二等座', count: '0' })).toBe(false);
    expect(hasAvailableSeat({ seat: '二等座', count: '无' })).toBe(false);
  });

  it('只统计有票席别的最低价', () => {
    expect(lowestPrice(ok(120))).toBe(120);
    expect(lowestPrice(ok(undefined, '无'))).toBeUndefined();
    expect(lowestPrice({
      availability: {
        status: 'ok',
        items: [
          { seat: '二等座', count: '无', price: 100 },
          { seat: '一等座', count: '有', price: 180 },
        ],
      },
    })).toBe(180);
  });

  it('跨天车次按出发分钟数取对应日期', () => {
    const item = view('plan-1', [
      leg('G1', '甲', '乙', 8 * 60),
      leg('D2', '乙', '丙', 25 * 60),
    ]);
    expect(legQueries(item, '2026-12-05')).toEqual([
      { train: 'G1', date: '2026-12-05', from: '甲', to: '乙' },
      { train: 'D2', date: '2026-12-06', from: '乙', to: '丙' },
    ]);
    expect(queryKey(legQueries(item, '2026-12-05')[0])).toBe('G1\t2026-12-05\t甲\t乙');
  });

  it('汇总整条方案：全部有票、部分无票、不可用、缺段与缺价', () => {
    const queries = [
      { train: 'G1', date: '2026-12-05', from: '甲', to: '乙' },
      { train: 'D2', date: '2026-12-05', from: '乙', to: '丙' },
    ];
    const results = new Map([
      [queryKey(queries[0]), ok(120)],
      [queryKey(queries[1]), ok(80)],
    ]);
    expect(summarizePlan(queries, results)).toEqual({
      status: 'available',
      totalPrice: 200,
      queried: 2,
      total: 2,
    });

    const soldOut = new Map(results);
    soldOut.set(queryKey(queries[1]), ok(80, '无'));
    expect(summarizePlan(queries, soldOut).status).toBe('soldOut');
    expect(summarizePlan(queries, soldOut).totalPrice).toBeUndefined();

    const unavailable = new Map(results);
    unavailable.set(queryKey(queries[1]), {
      availability: { status: 'error', message: '上游超时' },
    });
    expect(summarizePlan(queries, unavailable)).toMatchObject({
      status: 'unavailable',
      reason: 'error',
    });

    const notFound = new Map(results);
    notFound.set(queryKey(queries[1]), {
      availability: {
        status: 'unavailable',
        reason: 'notFound',
        message: '该日期未查到本次列车余票信息',
      },
    });
    expect(summarizePlan(queries, notFound)).toMatchObject({
      status: 'unavailable',
      reason: 'notFound',
    });

    expect(summarizePlan(queries, new Map([[queryKey(queries[0]), ok(120)]]))).toEqual({
      status: 'partial',
      totalPrice: undefined,
      queried: 1,
      total: 2,
    });

    const missingPrice = new Map(results);
    missingPrice.set(queryKey(queries[1]), ok(undefined));
    expect(summarizePlan(queries, missingPrice)).toEqual({
      status: 'available',
      totalPrice: undefined,
      queried: 2,
      total: 2,
    });
  });

  it('首屏批量只取整份方案，去重并守住 8 段上限', () => {
    const first = view('first', [
      leg('G1', '甲', '乙', 60),
      leg('D2', '乙', '丙', 120),
    ]);
    const second = view('second', [
      leg('G1', '甲', '乙', 60),
      leg('G3', '乙', '丁', 150),
    ]);
    const tooLarge = view('too-large', [
      leg('G4', '甲', '戊', 60),
      leg('G5', '戊', '己', 120),
      leg('G6', '己', '庚', 180),
      leg('G7', '庚', '辛', 240),
      leg('G8', '辛', '壬', 300),
      leg('G9', '壬', '癸', 360),
      leg('G10', '癸', '子', 420),
    ]);

    const batch = selectAutoBatch([first, second, tooLarge], '2026-12-05');
    expect(batch.signatures).toEqual(['first', 'second']);
    expect(batch.queries).toHaveLength(3);

    expect(selectAutoBatch([first, second], '2026-12-05', 2, 2)).toEqual({
      queries: legQueries(first, '2026-12-05'),
      signatures: ['first'],
    });
    expect(selectAutoBatch([first, second], '2026-12-05', 1).signatures).toEqual(['first']);
  });

  it('按已知总价升序，未知价格保持原顺序', () => {
    const views = [
      view('a', [leg('G1', '甲', '乙', 60)]),
      view('b', [leg('G2', '甲', '乙', 60)]),
      view('c', [leg('G3', '甲', '乙', 60)]),
      view('d', [leg('G4', '甲', '乙', 60)]),
    ];
    const summaries = new Map<string, PlanOnlineSummary>([
      ['a', { status: 'available', totalPrice: 200, queried: 1, total: 1 }],
      ['b', { status: 'available', totalPrice: 100, queried: 1, total: 1 }],
      ['d', { status: 'available', totalPrice: 300, queried: 1, total: 1 }],
    ]);
    expect(
      sortJourneyViews(views, new Map(), { field: 'duration', direction: 'asc' }),
    ).toEqual(views);
    expect(
      sortJourneyViews(views, summaries, { field: 'price', direction: 'asc' })
        .map((item) => item.signature),
    )
      .toEqual(['b', 'a', 'd', 'c']);
  });

  it('每个排序字段都支持升序和降序', () => {
    const a = view('a', [leg('G1', '甲', '乙', 600)]);
    a.firstDep = 600;
    a.arrival = 700;
    a.durationMinutes = 100;
    a.transferCount = 2;
    a.header.rideMinutes = 80;
    a.lines = [{ kind: 'wait', minutes: 20 }];
    a.highSpeedLegs = 1;
    const b = view('b', [leg('G2', '甲', '乙', 500)]);
    b.firstDep = 500;
    b.arrival = 800;
    b.durationMinutes = 120;
    b.transferCount = 0;
    b.header.rideMinutes = 60;
    b.lines = [{ kind: 'wait', minutes: 40 }];
    b.highSpeedLegs = 0;
    const c = view('c', [leg('G3', '甲', '乙', 700)]);
    c.firstDep = 700;
    c.arrival = 900;
    c.durationMinutes = 90;
    c.transferCount = 1;
    c.header.rideMinutes = 70;
    c.lines = [{ kind: 'wait', minutes: 10 }];
    c.highSpeedLegs = 2;
    const views = [a, b, c];
    const summaries = new Map<string, PlanOnlineSummary>([
      ['a', { status: 'available', totalPrice: 300, queried: 1, total: 1 }],
      ['b', { status: 'available', totalPrice: 100, queried: 1, total: 1 }],
      ['c', { status: 'available', totalPrice: 200, queried: 1, total: 1 }],
    ]);
    const cases: Array<[JourneySortField, string[], string[]]> = [
      ['depart', ['b', 'a', 'c'], ['c', 'a', 'b']],
      ['arrive', ['a', 'b', 'c'], ['c', 'b', 'a']],
      ['duration', ['c', 'a', 'b'], ['b', 'a', 'c']],
      ['price', ['b', 'c', 'a'], ['a', 'c', 'b']],
      ['transfers', ['b', 'c', 'a'], ['a', 'c', 'b']],
      ['ride', ['b', 'c', 'a'], ['a', 'c', 'b']],
      ['wait', ['c', 'a', 'b'], ['b', 'a', 'c']],
      ['highSpeed', ['b', 'a', 'c'], ['c', 'a', 'b']],
    ];
    expect(JOURNEY_SORT_OPTIONS.map((option) => option.field)).toEqual(
      cases.map(([field]) => field),
    );
    expect(cases.every(([field]) => journeySortLabel(field).length > 0)).toBe(true);
    for (const [field, ascending, descending] of cases) {
      expect(
        sortJourneyViews(views, summaries, { field, direction: 'asc' })
          .map((item) => item.signature),
      ).toEqual(ascending);
      expect(
        sortJourneyViews(views, summaries, { field, direction: 'desc' })
          .map((item) => item.signature),
      ).toEqual(descending);
      expect(journeySortDirectionText(field, 'asc')).not.toBe(
        journeySortDirectionText(field, 'desc'),
      );
    }
  });

  it('跨日到达按绝对分钟排序，不比较钟点文本', () => {
    const early = view('early', [leg('G1', '甲', '乙', 100)]);
    early.firstDep = 100;
    early.arrival = 23 * 60;
    early.arriveText = '23:00';
    const late = view('late', [leg('G2', '甲', '乙', 100)]);
    late.firstDep = 100;
    late.arrival = 25 * 60;
    late.arriveText = '01:00';

    expect(
      sortJourneyViews([late, early], new Map(), {
        field: 'arrive',
        direction: 'asc',
      }).map((item) => item.signature),
    ).toEqual(['early', 'late']);
    expect(
      sortJourneyViews([late, early], new Map(), {
        field: 'arrive',
        direction: 'desc',
      }).map((item) => item.signature),
    ).toEqual(['late', 'early']);
  });

  it('未知票价在升序和降序中都固定排在已知价格之后', () => {
    const high = view('high', [leg('G1', '甲', '乙', 100)]);
    high.durationMinutes = 130;
    const unknownA = view('unknown-a', [leg('G2', '甲', '乙', 100)]);
    unknownA.durationMinutes = 100;
    const low = view('low', [leg('G3', '甲', '乙', 100)]);
    low.durationMinutes = 110;
    const unknownB = view('unknown-b', [leg('G4', '甲', '乙', 100)]);
    unknownB.durationMinutes = 120;
    const views = [high, unknownA, low, unknownB];
    const summaries = new Map<string, PlanOnlineSummary>([
      ['high', { status: 'available', totalPrice: 300, queried: 1, total: 1 }],
      ['low', { status: 'available', totalPrice: 100, queried: 1, total: 1 }],
    ]);

    expect(
      sortJourneyViews(views, summaries, { field: 'price', direction: 'asc' })
        .map((item) => item.signature),
    ).toEqual(['low', 'high', 'unknown-a', 'unknown-b']);
    expect(
      sortJourneyViews(views, summaries, { field: 'price', direction: 'desc' })
        .map((item) => item.signature),
    ).toEqual(['high', 'low', 'unknown-a', 'unknown-b']);
  });

  it('同值按全程用时、换乘、出发时间和原顺序稳定排序', () => {
    const a = view('a', [leg('G1', '甲', '乙', 100)]);
    a.firstDep = 100;
    a.durationMinutes = 120;
    a.transferCount = 0;
    const b = view('b', [leg('G2', '甲', '乙', 100)]);
    b.firstDep = 100;
    b.durationMinutes = 100;
    b.transferCount = 1;
    const c = view('c', [leg('G3', '甲', '乙', 100)]);
    c.firstDep = 100;
    c.durationMinutes = 100;
    c.transferCount = 0;
    const d = view('d', [leg('G4', '甲', '乙', 200)]);
    d.firstDep = 200;
    d.durationMinutes = 100;
    d.transferCount = 0;
    const e = view('e', [leg('G5', '甲', '乙', 200)]);
    e.firstDep = 200;
    e.durationMinutes = 100;
    e.transferCount = 0;

    expect(
      sortJourneyViews([a, b, c, d, e], new Map(), {
        field: 'depart',
        direction: 'asc',
      }).map((item) => item.signature),
    ).toEqual(['c', 'b', 'a', 'd', 'e']);

    const x = view('x', [leg('G6', '甲', '乙', 200)]);
    x.durationMinutes = 100;
    x.firstDep = 200;
    const y = view('y', [leg('G7', '甲', '乙', 100)]);
    y.durationMinutes = 100;
    y.firstDep = 100;
    expect(
      sortJourneyViews([x, y], new Map(), {
        field: 'duration',
        direction: 'asc',
      }).map((item) => item.signature),
    ).toEqual(['y', 'x']);
  });

  it('只看有票只保留已确认全部有票的方案', () => {
    const views = [
      view('a', [leg('G1', '甲', '乙', 60)]),
      view('b', [leg('G2', '甲', '乙', 60)]),
      view('c', [leg('G3', '甲', '乙', 60)]),
      view('d', [leg('G4', '甲', '乙', 60)]),
    ];
    const summaries = new Map<string, PlanOnlineSummary>([
      ['a', { status: 'available', totalPrice: 200, queried: 1, total: 1 }],
      ['b', { status: 'soldOut', queried: 1, total: 1 }],
      ['d', { status: 'available', totalPrice: 100, queried: 1, total: 1 }],
    ]);
    const available = filterAvailableViews(views, summaries);
    expect(available.map((item) => item.signature)).toEqual(['a', 'd']);
    expect(
      sortJourneyViews(available, summaries, { field: 'price', direction: 'asc' })
        .map((item) => item.signature),
    )
      .toEqual(['d', 'a']);
  });
});
