/** 查询执行器：同步、按查询补全、失效重跑与降级语义。 */
import { describe, expect, it } from 'bun:test';
import { SearchRunner } from '../src/server/searchRun';
import type {
  SearchRunDiscoveryPort,
  SearchRunEngine,
  SearchRunRequest,
} from '../src/server/searchRun';
import type { DiscoverWindowResult } from '../src/server/trainDiscovery';
import { TimetableData } from '../src/timetable';
import { Station } from '../src/types';
import type { Journey, SearchOutcome } from '../src/types';
import { DESKTOP_PROFILE } from '../src/types';
import { SearchOptions } from '../src/types';

const TRAVEL_ISO = '2026-11-30';

function outcome(journeys: number): SearchOutcome {
  return {
    journeys: Array.from({ length: journeys }, () => ({ legs: [] } as unknown as Journey)),
    views: [],
    stats: '',
    text: '',
    networkNotice: '',
    modeTitle: '',
    truncated: false,
    dataAsOf: TRAVEL_ISO,
    travelDate: TRAVEL_ISO,
    staleNotice: '',
  };
}

function discoverResult(overrides: Partial<DiscoverWindowResult> = {}): DiscoverWindowResult {
  return {
    serviceDate: TRAVEL_ISO,
    from: '甲站',
    to: '乙站',
    reason: '',
    cached: false,
    queried: 0,
    candidates: 0,
    missing: 0,
    remaining: 0,
    attempted: 0,
    created: 0,
    updated: 0,
    unchanged: 0,
    failed: 0,
    budgetSkipped: 0,
    requestFailed: false,
    skipped: [],
    ...overrides,
  };
}

interface Harness {
  engine: SearchRunEngine;
  order: string[];
  searches: number;
  invalidations: number;
  setOutcomes(...outcomes: SearchOutcome[]): void;
}

function harness(): Harness {
  const data = new TimetableData();
  const stationNames = ['甲站', '乙站', '丙站'];
  for (let i = 0; i < stationNames.length; i++) {
    const station = new Station();
    station.id = i;
    station.name = stationNames[i];
    data.stations.push(station);
    data.index.set(station.name, i);
  }

  const order: string[] = [];
  let outcomes = [outcome(1)];
  const state = { searches: 0, invalidations: 0 };
  const engine: SearchRunEngine = {
    getData: () => data,
    resolveStation: (name) => data.index.get(name) ?? -1,
    search: async () => {
      order.push('search');
      state.searches++;
      const next = outcomes.length > 1 ? outcomes.shift()! : outcomes[0];
      return next;
    },
    invalidateSnapshotWindow: () => {
      order.push('invalidate');
      state.invalidations++;
    },
  };
  return {
    engine,
    order,
    get searches() {
      return state.searches;
    },
    get invalidations() {
      return state.invalidations;
    },
    setOutcomes(...next) {
      outcomes = next;
    },
  };
}

function request(overrides: Partial<SearchRunRequest> = {}): SearchRunRequest {
  return {
    from: '甲站',
    to: '乙站',
    options: new SearchOptions(),
    profile: DESKTOP_PROFILE,
    travelDate: new Date(2026, 10, 30),
    ...overrides,
  };
}

interface DiscoverySpy {
  port: SearchRunDiscoveryPort;
  order: string[];
  planEffects: Array<{ plansBefore: number; plansAfter: number; serviceDate: string }>;
  direct: (result: DiscoverWindowResult | Error) => void;
  transfer: (result: {
    changed: boolean;
    remaining: number;
    results: DiscoverWindowResult[];
  } | Error) => void;
}

function discoverySpy(order: string[]): DiscoverySpy {
  let directReply: DiscoverWindowResult | Error = discoverResult();
  let transferReply:
    | { changed: boolean; remaining: number; results: DiscoverWindowResult[] }
    | Error = { changed: false, remaining: 0, results: [] };
  const planEffects: DiscoverySpy['planEffects'] = [];
  return {
    order,
    planEffects,
    direct(result) {
      directReply = result;
    },
    transfer(result) {
      transferReply = result;
    },
    port: {
      async direct(input) {
        order.push('direct');
        if (directReply instanceof Error) throw directReply;
        return { ...directReply, serviceDate: input.serviceDate };
      },
      async transfer() {
        order.push('transfer');
        if (transferReply instanceof Error) throw transferReply;
        return transferReply;
      },
      recordPlanEffect(delta) {
        order.push('planEffect');
        planEffects.push(delta);
      },
    },
  };
}

describe('SearchRunner', () => {
  it('没有乘车日时不触达同步与补全', async () => {
    const h = harness();
    let syncs = 0;
    const spy = discoverySpy(h.order);
    const runner = new SearchRunner({
      engine: h.engine,
      snapshot: {
        has: () => false,
        sync: async () => {
          syncs++;
          throw new Error('不应同步');
        },
      },
      discovery: spy.port,
      syncPolicy: 'if-missing',
    });

    const result = await runner.run(request({ travelDate: undefined }));

    expect(syncs).toBe(0);
    expect(h.order).toEqual(['search']);
    expect(result.sync.status).toBe('noop');
    expect(result.pending).toBe(0);
    expect(result.discoveryNotice).toBe('');
  });

  it('if-missing 缺快照时先同步，再直达补全，最后搜索', async () => {
    const h = harness();
    const spy = discoverySpy(h.order);
    spy.direct(discoverResult({ created: 1 }));
    let hasSnapshot = false;
    let syncDays = 0;
    const runner = new SearchRunner({
      engine: h.engine,
      snapshot: {
        has: () => hasSnapshot,
        sync: async (_serviceDate, days) => {
          h.order.push('sync');
          syncDays = days;
          hasSnapshot = true;
          return {
            travelDate: TRAVEL_ISO,
            window: {
              travelDate: TRAVEL_ISO,
              start: TRAVEL_ISO,
              end: TRAVEL_ISO,
              days: 1,
              dates: [TRAVEL_ISO],
            },
            budget: 1,
            refreshed: [TRAVEL_ISO],
            failed: [],
            skipped: [],
            remaining: 0,
            identities: 1,
            entries: [],
          };
        },
      },
      discovery: spy.port,
      syncPolicy: 'if-missing',
    });

    const result = await runner.run(request());

    expect(h.order).toEqual([
      'sync',
      'invalidate',
      'direct',
      'invalidate',
      'search',
      'transfer',
    ]);
    expect(syncDays).toBe(new SearchOptions().maxArrivalDays);
    expect(result.sync.status).toBe('synced');
    expect(result.sync.report?.refreshed).toEqual([TRAVEL_ISO]);
    expect(result.pending).toBe(0);
  });

  it('已有快照时 if-missing 不重复同步', async () => {
    const h = harness();
    let syncs = 0;
    const runner = new SearchRunner({
      engine: h.engine,
      snapshot: {
        has: () => true,
        sync: async () => {
          syncs++;
          throw new Error('不应同步');
        },
      },
      discovery: discoverySpy(h.order).port,
      syncPolicy: 'if-missing',
    });

    const result = await runner.run(request());

    expect(syncs).toBe(0);
    expect(result.sync.status).toBe('fresh');
  });

  it('always 即使已有快照也会同步', async () => {
    const h = harness();
    let syncs = 0;
    const runner = new SearchRunner({
      engine: h.engine,
      snapshot: {
        has: () => true,
        sync: async () => {
          syncs++;
          return {
            travelDate: TRAVEL_ISO,
            window: {
              travelDate: TRAVEL_ISO,
              start: TRAVEL_ISO,
              end: TRAVEL_ISO,
              days: 1,
              dates: [TRAVEL_ISO],
            },
            budget: 1,
            refreshed: [],
            failed: [],
            skipped: [],
            remaining: 0,
            identities: 0,
            entries: [],
          };
        },
      },
      discovery: discoverySpy(h.order).port,
      syncPolicy: 'always',
    });

    const result = await runner.run(request());

    expect(syncs).toBe(1);
    expect(result.sync.status).toBe('synced');
  });

  it('换乘段补全在搜索后执行，changed 时重跑一次搜索并记录规划效果', async () => {
    const h = harness();
    h.setOutcomes(outcome(1), outcome(2));
    const spy = discoverySpy(h.order);
    spy.direct(discoverResult());
    spy.transfer({
      changed: true,
      remaining: 1,
      results: [discoverResult({ created: 1 })],
    });
    const runner = new SearchRunner({
      engine: h.engine,
      snapshot: { has: () => true, sync: async () => { throw new Error('不应同步'); } },
      discovery: spy.port,
      syncPolicy: 'if-missing',
    });

    const result = await runner.run(request());

    expect(h.order).toEqual([
      'direct',
      'search',
      'transfer',
      'invalidate',
      'search',
      'planEffect',
    ]);
    expect(h.searches).toBe(2);
    expect(result.outcome.journeys.length).toBe(2);
    expect(spy.planEffects).toEqual([
      { serviceDate: TRAVEL_ISO, fromStation: '甲站', toStation: '乙站', plansBefore: 1, plansAfter: 2 },
    ]);
  });

  it('补全失败只记录日志，不影响搜索结果', async () => {
    const h = harness();
    h.setOutcomes(outcome(2));
    const spy = discoverySpy(h.order);
    spy.direct(new Error('大屏超时'));
    spy.transfer(new Error('换乘大屏超时'));
    const logs: string[] = [];
    const runner = new SearchRunner({
      engine: h.engine,
      snapshot: { has: () => true, sync: async () => { throw new Error('不应同步'); } },
      discovery: spy.port,
      syncPolicy: 'if-missing',
      log: (line) => logs.push(line),
    });

    const result = await runner.run(request());

    expect(result.outcome.journeys.length).toBe(2);
    expect(h.searches).toBe(1);
    expect(logs.some((line) => line.indexOf('按查询补全失败（不影响搜索）') >= 0)).toBe(true);
    expect(logs.some((line) => line.indexOf('换乘段补全失败（不影响搜索）') >= 0)).toBe(true);
  });

  it('同步失败时返回 failed，并在无快照时跳过直达补全', async () => {
    const h = harness();
    const spy = discoverySpy(h.order);
    const logs: string[] = [];
    const runner = new SearchRunner({
      engine: h.engine,
      snapshot: {
        has: () => false,
        sync: async () => {
          h.order.push('sync');
          throw new Error('网络不可用');
        },
      },
      discovery: spy.port,
      syncPolicy: 'if-missing',
      log: (line) => logs.push(line),
    });

    const result = await runner.run(request());

    expect(h.order).toEqual(['sync', 'search', 'transfer']);
    expect(result.sync.status).toBe('failed');
    expect(result.sync.notice).toContain(TRAVEL_ISO);
    expect(logs.some((line) => line.indexOf('快照同步失败') >= 0)).toBe(true);
  });

  it('同步失败后在退避期内不重复请求', async () => {
    const h = harness();
    let syncs = 0;
    const runner = new SearchRunner({
      engine: h.engine,
      snapshot: {
        has: () => false,
        sync: async () => {
          syncs++;
          throw new Error('网络不可用');
        },
      },
      syncPolicy: 'if-missing',
      syncRetryMs: 60_000,
      now: () => 1_000_000,
    });

    await runner.run(request());
    const second = await runner.run(request());

    expect(syncs).toBe(1);
    expect(second.sync.status).toBe('failed');
    expect(second.sync.notice).toContain('未成功');
  });

  it('汇总补全剩余量并生成提示', async () => {
    const h = harness();
    h.setOutcomes(outcome(1));
    const spy = discoverySpy(h.order);
    spy.direct(discoverResult({ remaining: 2 }));
    spy.transfer({
      changed: false,
      remaining: 1,
      results: [discoverResult({ remaining: 1 })],
    });
    const runner = new SearchRunner({
      engine: h.engine,
      snapshot: { has: () => true, sync: async () => { throw new Error('不应同步'); } },
      discovery: spy.port,
      syncPolicy: 'if-missing',
    });

    const result = await runner.run(request());

    expect(result.pending).toBe(3);
    expect(result.discoveryNotice).toContain('3 趟');
  });
});
