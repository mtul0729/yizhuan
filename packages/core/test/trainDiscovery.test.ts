/** 按查询补全：车站大屏找缺失车次，过滤顺序，预算与缓存。 */
import { afterEach, describe, expect, it } from 'bun:test';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import type { PlatformBridge } from '../src/bridge';
import { Journey } from '../src/types';
import { SqliteSnapshotStore } from '../src/server/snapshotStore';
import { SqliteTrainOverrideStore } from '../src/server/trainOverrideStore';
import {
  SqliteDiscoveryStatsStore,
  type DiscoveryAuditDelta,
} from '../src/server/discoveryStatsStore';
import {
  DISCOVERY_CACHE_NAMESPACE,
  collectTransferTargets,
  discoverTransferSegments,
  discoverWindowTrains,
} from '../src/server/trainDiscovery';
import type { JsonCacheStore } from '../src/server/upstreamCache';

const dirs: string[] = [];
const closers: Array<() => void> = [];
const BRIDGE = {} as unknown as PlatformBridge;

function tempDb(): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'train-transfer-discovery-'));
  dirs.push(dir);
  return path.join(dir, 'snapshots.db');
}

function open(dbPath: string): SqliteSnapshotStore {
  const store = new SqliteSnapshotStore(dbPath);
  closers.push(() => store.close());
  return store;
}

function timetable(serviceDate: string, blocks: string[]): string {
  return [
    '离线数据版本：test',
    '开行日期：' + serviceDate.replace(/-/g, '/'),
    '共计' + blocks.length + '趟',
    '',
    blocks.join('\n\n'),
  ].join('\n');
}

function memoryCache(): JsonCacheStore {
  const values = new Map<string, unknown>();
  return {
    get(namespace, key) {
      return values.get(namespace + '|' + key) ?? null;
    },
    set(namespace, key, value) {
      values.set(namespace + '|' + key, value);
    },
    delete(namespace, key) {
      values.delete(namespace + '|' + key);
    },
  };
}

const dayBlocks = ['G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00'];

function trainLeg(trainId: number, fromStation: number, toStation: number, serviceDate: string) {
  return {
    trainId,
    code: 'G' + trainId,
    fromStation,
    toStation,
    depAbs: 0,
    arrAbs: 60,
    serviceDate,
  };
}

afterEach(() => {
  while (closers.length > 0) closers.pop()?.();
  while (dirs.length > 0) fs.rmSync(dirs.pop() as string, { recursive: true, force: true });
});

describe('discoverWindowTrains', () => {
  it('只在两站都出现的车次里找缺失，并写入覆盖', async () => {
    const dbPath = tempDb();
    const store = open(dbPath);
    await store.write('2026-12-07', timetable('2026-12-07', dayBlocks));
    const result = await discoverWindowTrains({
      serviceDate: '2026-12-07',
      from: '甲站',
      to: '乙站',
      bridge: BRIDGE,
      store,
      runtimeDir: '/tmp/unused',
      cache: memoryCache(),
      discover: async () => ({
        queried: 2,
        trains: [
          { code: 'G1', trainNo: '240000G1', from: '甲站', to: '乙站', stopLines: [] },
          { code: 'G7', trainNo: '240000G7', from: '甲站', to: '丙站', stopLines: [] },
          { code: 'G9', trainNo: '240000G9', from: '甲站', to: '乙站', stopLines: [] },
        ],
        byStationName: new Map([
          ['甲站', new Set(['G1', 'G9'])],
          ['乙站', new Set(['G1', 'G9', 'G7'])],
        ]),
      }),
      fetchStops: async () => [
        '甲站\t11:00\t11:00',
        '乙站\t13:00\t13:00',
      ],
    });
    expect(result).toMatchObject({ candidates: 2, missing: 1, created: 1, updated: 0 });
    expect(store.read('2026-12-07')?.text).toContain('G9\n甲站\t11:00\t11:00');
    const overrides = new SqliteTrainOverrideStore(dbPath);
    closers.push(() => overrides.close());
    expect(overrides.count('2026-12-07')).toBe(1);
  });

  it('车站大屏结果命中缓存后不再请求', async () => {
    const store = open(tempDb());
    await store.write('2026-12-07', timetable('2026-12-07', dayBlocks));
    const cache = memoryCache();
    const options = {
      serviceDate: '2026-12-07',
      from: '甲站',
      to: '乙站',
      bridge: BRIDGE,
      store,
      runtimeDir: '/tmp/unused',
      cache,
      discover: async () => ({
        queried: 2,
        trains: [
          { code: 'G9', trainNo: '240000G9', from: '甲站', to: '乙站', stopLines: [] },
        ],
        byStationName: new Map([
          ['甲站', new Set(['G9'])],
          ['乙站', new Set(['G9'])],
        ]),
      }),
      fetchStops: async () => ['甲站\t11:00\t11:00', '乙站\t13:00\t13:00'],
    };
    const first = await discoverWindowTrains(options);
    expect(first.cached).toBe(false);
    expect(first.created).toBe(1);
    const second = await discoverWindowTrains(options);
    expect(second.cached).toBe(true);
    expect(second.queried).toBe(0);
    expect(second.created).toBe(0);
  });

  it('两站交集为空时，按出发站大屏的终到站兜底补车次', async () => {
    const store = open(tempDb());
    await store.write('2026-12-07', timetable('2026-12-07', dayBlocks));
    const result = await discoverWindowTrains({
      serviceDate: '2026-12-07',
      from: '甲站',
      to: '乙站',
      bridge: BRIDGE,
      store,
      runtimeDir: '/tmp/unused',
      discover: async () => ({
        queried: 2,
        trains: [
          { code: 'G1', trainNo: '240000G1', from: '甲站', to: '乙站', stopLines: [] },
          { code: 'G9', trainNo: '240000G9', from: '丙站', to: '乙站', stopLines: [] },
        ],
        // 乙站大屏漏了 G9，交集只剩已入库的 G1。
        byStationName: new Map([
          ['甲站', new Set(['G1', 'G9'])],
          ['乙站', new Set(['G1'])],
        ]),
      }),
      fetchStops: async () => ['丙站\t10:00\t10:00', '甲站\t12:00\t12:00', '乙站\t14:00\t14:00'],
    });
    expect(result.missing).toBe(1);
    expect(result.created).toBe(1);
    expect(store.read('2026-12-07')?.text).toContain('G9\n丙站\t10:00\t10:00');
  });

  it('终到站不匹配时不拉停站，避免把预算花在无关方向', async () => {
    const store = open(tempDb());
    await store.write('2026-12-07', timetable('2026-12-07', dayBlocks));
    let fetched = 0;
    const result = await discoverWindowTrains({
      serviceDate: '2026-12-07',
      from: '甲站',
      to: '乙站',
      bridge: BRIDGE,
      store,
      runtimeDir: '/tmp/unused',
      discover: async () => ({
        queried: 2,
        trains: [
          { code: 'G1', trainNo: '240000G1', from: '甲站', to: '乙站', stopLines: [] },
          { code: 'G7', trainNo: '240000G7', from: '甲站', to: '丙站', stopLines: [] },
        ],
        byStationName: new Map([
          ['甲站', new Set(['G1', 'G7'])],
          ['乙站', new Set(['G1'])],
        ]),
      }),
      fetchStops: async () => {
        fetched++;
        return ['甲站\t11:00\t11:00', '乙站\t13:00\t13:00'];
      },
    });
    expect(fetched).toBe(0);
    expect(result.created).toBe(0);
    expect(result.reason).toContain('终到');
  });

  it('反方向车次不参与交集候选', async () => {
    const store = open(tempDb());
    await store.write('2026-12-07', timetable('2026-12-07', dayBlocks));
    let fetched = 0;
    const result = await discoverWindowTrains({
      serviceDate: '2026-12-07',
      from: '甲站',
      to: '乙站',
      bridge: BRIDGE,
      store,
      runtimeDir: '/tmp/unused',
      discover: async () => ({
        queried: 2,
        trains: [
          { code: 'G1', trainNo: '240000G1', from: '甲站', to: '乙站', stopLines: [] },
          { code: 'G5', trainNo: '240000G5', from: '乙站', to: '丙站', stopLines: [] },
        ],
        byStationName: new Map([
          ['甲站', new Set(['G1', 'G5'])],
          ['乙站', new Set(['G1', 'G5'])],
        ]),
      }),
      fetchStops: async () => {
        fetched++;
        return ['乙站\t11:00\t11:00', '丙站\t13:00\t13:00'];
      },
    });
    expect(fetched).toBe(0);
    expect(result.missing).toBe(0);
    expect(result.remaining).toBe(0);
  });

  it('终到查询起点的反方向车次不参与交集候选', async () => {
    const store = open(tempDb());
    await store.write('2026-12-07', timetable('2026-12-07', dayBlocks));
    let fetched = 0;
    const result = await discoverWindowTrains({
      serviceDate: '2026-12-07',
      from: '甲站',
      to: '乙站',
      bridge: BRIDGE,
      store,
      runtimeDir: '/tmp/unused',
      discover: async () => ({
        queried: 2,
        trains: [
          { code: 'G1', trainNo: '240000G1', from: '甲站', to: '乙站', stopLines: [] },
          { code: 'G6', trainNo: '240000G6', from: '丙站', to: '甲站', stopLines: [] },
        ],
        byStationName: new Map([
          ['甲站', new Set(['G1', 'G6'])],
          ['乙站', new Set(['G1', 'G6'])],
        ]),
      }),
      fetchStops: async () => {
        fetched++;
        return ['乙站\t11:00\t11:00', '甲站\t13:00\t13:00'];
      },
    });
    expect(fetched).toBe(0);
    expect(result.missing).toBe(0);
    expect(result.remaining).toBe(0);
  });

  it('旧缓存里的终到查询起点反方向车次也会被过滤', async () => {
    const store = open(tempDb());
    await store.write('2026-12-07', timetable('2026-12-07', dayBlocks));
    const cache = memoryCache();
    cache.set(DISCOVERY_CACHE_NAMESPACE, '2026-12-07|甲站|乙站|v5', [
      { code: 'G1', trainNo: '240000G1', from: '甲站', to: '乙站' },
      { code: 'G6', trainNo: '240000G6', from: '丙站', to: '甲站' },
    ]);
    let fetched = 0;
    const result = await discoverWindowTrains({
      serviceDate: '2026-12-07',
      from: '甲站',
      to: '乙站',
      bridge: BRIDGE,
      store,
      runtimeDir: '/tmp/unused',
      cache,
      discover: async () => {
        throw new Error('不应联网');
      },
      fetchStops: async () => {
        fetched++;
        return [];
      },
    });
    expect(result.cached).toBe(true);
    expect(result.candidates).toBe(1);
    expect(result.missing).toBe(0);
    expect(result.attempted).toBe(0);
    expect(fetched).toBe(0);
  });

  it('换乘段仍按换乘站与终点的交集补全', async () => {
    const store = open(tempDb());
    await store.write('2026-12-07', timetable('2026-12-07', dayBlocks));
    const queriedStations: string[][] = [];
    const result = await discoverWindowTrains({
      serviceDate: '2026-12-07',
      from: '乙站',
      to: '丙站',
      bridge: BRIDGE,
      store,
      runtimeDir: '/tmp/unused',
      discover: async (_date, stationNames) => {
        queriedStations.push(stationNames);
        return {
          queried: stationNames.length,
          trains: [
            { code: 'G21', trainNo: '24000G21', from: '丁站', to: '丙站', stopLines: [] },
            { code: 'G25', trainNo: '24000G25', from: '乙站', to: '戊站', stopLines: [] },
          ],
          byStationName: new Map([
            ['乙站', new Set(['G21', 'G25'])],
            ['丙站', new Set(['G21'])],
          ]),
        };
      },
      fetchStops: async () => ['丁站\t09:00\t09:00', '乙站\t11:00\t11:00', '丙站\t15:00\t15:00'],
    });
    expect(queriedStations).toEqual([['乙站', '丙站']]);
    expect(result.created).toBe(1);
    expect(store.read('2026-12-07')?.text).toContain('G21\n丁站\t09:00\t09:00');
  });

  it('本地有车次但缺查询起点时重新校正停站', async () => {
    const store = open(tempDb());
    await store.write('2026-12-07', timetable('2026-12-07', [
      'G1\n乙站\t08:00\t08:00\n丙站\t10:00\t10:00',
    ]));
    const result = await discoverWindowTrains({
      serviceDate: '2026-12-07',
      from: '甲站',
      to: '乙站',
      bridge: BRIDGE,
      store,
      runtimeDir: '/tmp/unused',
      discover: async () => ({
        queried: 2,
        trains: [
          { code: 'G1', trainNo: '240000G1', from: '甲站', to: '丙站', stopLines: [] },
        ],
        byStationName: new Map([
          ['甲站', new Set(['G1'])],
          ['乙站', new Set(['G1'])],
        ]),
      }),
      fetchStops: async () => ['甲站\t06:00\t06:00', '乙站\t08:00\t08:00', '丙站\t10:00\t10:00'],
    });
    expect(result.missing).toBe(1);
    expect(result.updated).toBe(1);
    expect(store.read('2026-12-07')?.text).toContain('甲站\t06:00\t06:00');
  });

  it('本地以查询终点为终到站时不再重复校正', async () => {
    const store = open(tempDb());
    await store.write('2026-12-07', timetable('2026-12-07', dayBlocks));
    let fetched = 0;
    const result = await discoverWindowTrains({
      serviceDate: '2026-12-07',
      from: '甲站',
      to: '乙站',
      bridge: BRIDGE,
      store,
      runtimeDir: '/tmp/unused',
      discover: async () => ({
        queried: 2,
        trains: [
          { code: 'G1', trainNo: '240000G1', from: '甲站', to: '乙站', stopLines: [] },
        ],
        byStationName: new Map([
          ['甲站', new Set(['G1'])],
          ['乙站', new Set(['G1'])],
        ]),
      }),
      fetchStops: async () => {
        fetched++;
        return ['甲站\t08:00\t08:00', '乙站\t10:00\t10:00'];
      },
    });
    expect(fetched).toBe(0);
    expect(result.missing).toBe(0);
    expect(result.updated).toBe(0);
  });

  it('本地缺终点且该站不是终到站时重新校正', async () => {
    const store = open(tempDb());
    await store.write('2026-12-07', timetable('2026-12-07', [
      'G1\n甲站\t06:00\t06:00\n丙站\t08:00\t08:00',
    ]));
    const result = await discoverWindowTrains({
      serviceDate: '2026-12-07',
      from: '甲站',
      to: '乙站',
      bridge: BRIDGE,
      store,
      runtimeDir: '/tmp/unused',
      discover: async () => ({
        queried: 2,
        trains: [
          { code: 'G1', trainNo: '240000G1', from: '甲站', to: '乙站', stopLines: [] },
        ],
        byStationName: new Map([
          ['甲站', new Set(['G1'])],
          ['乙站', new Set(['G1'])],
        ]),
      }),
      fetchStops: async () => ['甲站\t06:00\t06:00', '乙站\t08:00\t08:00'],
    });
    expect(result.missing).toBe(1);
    expect(result.updated).toBe(1);
    expect(store.read('2026-12-07')?.text).toContain('乙站\t08:00\t08:00');
  });

  it('预算为 0 时不取停站', async () => {
    const store = open(tempDb());
    await store.write('2026-12-07', timetable('2026-12-07', dayBlocks));
    const result = await discoverWindowTrains({
      serviceDate: '2026-12-07',
      from: '甲站',
      to: '乙站',
      bridge: BRIDGE,
      store,
      runtimeDir: '/tmp/unused',
      budget: 0,
      discover: async () => ({
        queried: 2,
        trains: [
          { code: 'G9', trainNo: '240000G9', from: '甲站', to: '乙站', stopLines: [] },
        ],
        byStationName: new Map([
          ['甲站', new Set(['G9'])],
          ['乙站', new Set(['G9'])],
        ]),
      }),
      fetchStops: async () => ['甲站\t11:00\t11:00', '乙站\t13:00\t13:00'],
    });
    expect(result.missing).toBe(1);
    expect(result.remaining).toBe(1);
    expect(result.created).toBe(0);
    expect(result.reason).toContain('预算');
  });

  it('预算不够时返回剩余未补车次数', async () => {
    const store = open(tempDb());
    await store.write('2026-12-07', timetable('2026-12-07', dayBlocks));
    const result = await discoverWindowTrains({
      serviceDate: '2026-12-07',
      from: '甲站',
      to: '乙站',
      bridge: BRIDGE,
      store,
      runtimeDir: '/tmp/unused',
      budget: 1,
      discover: async () => ({
        queried: 2,
        trains: [
          { code: 'G2', trainNo: '240000G2', from: '甲站', to: '乙站', stopLines: [] },
          { code: 'G3', trainNo: '240000G3', from: '甲站', to: '乙站', stopLines: [] },
        ],
        byStationName: new Map([
          ['甲站', new Set(['G2', 'G3'])],
          ['乙站', new Set(['G2', 'G3'])],
        ]),
      }),
      fetchStops: async () => ['甲站\t11:00\t11:00', '乙站\t13:00\t13:00'],
    });
    expect(result.missing).toBe(2);
    expect(result.created).toBe(1);
    expect(result.remaining).toBe(1);
  });

  it('停站顺序不经过查询区间时跳过', async () => {
    const store = open(tempDb());
    await store.write('2026-12-07', timetable('2026-12-07', dayBlocks));
    const result = await discoverWindowTrains({
      serviceDate: '2026-12-07',
      from: '甲站',
      to: '乙站',
      bridge: BRIDGE,
      store,
      runtimeDir: '/tmp/unused',
      discover: async () => ({
        queried: 2,
        trains: [
          { code: 'G9', trainNo: '240000G9', from: '丙站', to: '丁站', stopLines: [] },
        ],
        byStationName: new Map([
          ['甲站', new Set(['G9'])],
          ['乙站', new Set(['G9'])],
        ]),
      }),
      fetchStops: async () => ['乙站\t11:00\t11:00', '甲站\t13:00\t13:00'],
    });
    expect(result.created).toBe(0);
    expect(result.skipped[0].reason).toContain('不经过');
    expect(store.read('2026-12-07')?.text).not.toContain('G9');
  });

  it('车站大屏失败时返回原因，不抛错', async () => {
    const store = open(tempDb());
    await store.write('2026-12-07', timetable('2026-12-07', dayBlocks));
    const recorded: DiscoveryAuditDelta[] = [];
    const result = await discoverWindowTrains({
      serviceDate: '2026-12-07',
      from: '甲站',
      to: '乙站',
      bridge: BRIDGE,
      store,
      runtimeDir: '/tmp/unused',
      stats: {
        record(delta) {
          recorded.push(delta);
          return true;
        },
      },
      discover: async () => {
        throw new Error('boom');
      },
    });
    expect(result.reason).toContain('车站大屏请求失败');
    expect(result.requestFailed).toBe(true);
    expect(result.created).toBe(0);
    expect(recorded).toHaveLength(1);
    expect(recorded[0].requestFailed).toBe(true);
  });

  it('没有该日快照时不算一次发现尝试', async () => {
    const store = open(tempDb());
    const recorded: DiscoveryAuditDelta[] = [];
    const result = await discoverWindowTrains({
      serviceDate: '2026-12-07',
      from: '甲站',
      to: '乙站',
      bridge: BRIDGE,
      store,
      runtimeDir: '/tmp/unused',
      stats: {
        record(delta) {
          recorded.push(delta);
          return true;
        },
      },
    });
    expect(result.reason).toContain('没有快照');
    expect(recorded).toEqual([]);
  });

  it('区分停站失败与跳过，并写入发现观测', async () => {
    const dbPath = tempDb();
    const store = open(dbPath);
    await store.write('2026-12-07', timetable('2026-12-07', dayBlocks));
    const stats = new SqliteDiscoveryStatsStore(dbPath);
    closers.push(() => stats.close());
    const result = await discoverWindowTrains({
      serviceDate: '2026-12-07',
      from: '甲站',
      to: '乙站',
      bridge: BRIDGE,
      store,
      runtimeDir: '/tmp/unused',
      budget: 2,
      stats,
      now: () => Date.UTC(2026, 11, 1, 10, 0, 0),
      discover: async () => ({
        queried: 2,
        trains: [
          { code: 'G9', trainNo: '240000G9', from: '甲站', to: '乙站', stopLines: [] },
          { code: 'G10', trainNo: '240000G10', from: '甲站', to: '乙站', stopLines: [] },
        ],
        byStationName: new Map([
          ['甲站', new Set(['G9', 'G10'])],
          ['乙站', new Set(['G9', 'G10'])],
        ]),
      }),
      fetchStops: async (trainNo) => {
        if (trainNo === '240000G9') throw new Error('timeout');
        return ['乙站\t11:00\t11:00', '甲站\t13:00\t13:00'];
      },
    });
    expect(result).toMatchObject({ attempted: 2, created: 0, failed: 1 });
    expect(result.skipped).toHaveLength(1);
    expect(result.skipped[0].reason).toContain('不经过');

    const rows = stats.list();
    expect(rows).toHaveLength(1);
    expect(rows[0]).toMatchObject({
      serviceDate: '2026-12-07',
      fromStation: '甲站',
      toStation: '乙站',
      runs: 1,
      attempted: 2,
      failed: 1,
      skipped: 1,
      skipNoTrainNo: 0,
      skipNotInSequence: 1,
      skipSparseStops: 0,
      skipOther: 0,
      created: 0,
      lastRemaining: 0,
      lastAt: '2026-12-01T10:00:00.000Z',
    });
  });

  it('缺少 train_no 的候选单独归因', async () => {
    const dbPath = tempDb();
    const store = open(dbPath);
    await store.write('2026-12-07', timetable('2026-12-07', dayBlocks));
    const stats = new SqliteDiscoveryStatsStore(dbPath);
    closers.push(() => stats.close());
    const result = await discoverWindowTrains({
      serviceDate: '2026-12-07',
      from: '甲站',
      to: '乙站',
      bridge: BRIDGE,
      store,
      runtimeDir: '/tmp/unused',
      stats,
      discover: async () => ({
        queried: 2,
        trains: [
          { code: 'G9', trainNo: '', from: '甲站', to: '乙站', stopLines: [] },
        ],
        byStationName: new Map([
          ['甲站', new Set(['G9'])],
          ['乙站', new Set(['G9'])],
        ]),
      }),
      fetchStops: async () => {
        throw new Error('不应拉停站');
      },
    });
    expect(result.skipped[0].reason).toContain('train_no');
    expect(stats.list()[0]).toMatchObject({
      skipped: 1,
      skipNoTrainNo: 1,
      skipNotInSequence: 0,
      skipSparseStops: 0,
      skipOther: 0,
    });
  });
});

describe('discovery cache namespace', () => {
  it('使用独立 namespace', () => {
    expect(DISCOVERY_CACHE_NAMESPACE).toBe('station-board');
  });
});

describe('collectTransferTargets', () => {
  const names = (id: number) => ['甲', '乙', '丙', '丁', '戊'][id] || '';

  it('取每趟行程最后一段的出发站与服务日', () => {
    const first = new Journey();
    first.legs = [
      trainLeg(1, 0, 1, '2026-12-07'),
      trainLeg(2, 1, 2, '2026-12-08'),
    ];
    const second = new Journey();
    second.legs = [
      trainLeg(3, 0, 4, '2026-12-07'),
      trainLeg(5, 4, 2, '2026-12-09'),
    ];
    expect(collectTransferTargets([first, second], names, 2)).toEqual([
      { serviceDate: '2026-12-08', hub: '乙' },
      { serviceDate: '2026-12-09', hub: '戊' },
    ]);
  });

  it('同名换乘站只算一次', () => {
    const journeys = [new Journey(), new Journey()];
    journeys[0].legs = [trainLeg(1, 0, 1, '2026-12-07'), trainLeg(2, 1, 2, '2026-12-07')];
    journeys[1].legs = [trainLeg(3, 0, 1, '2026-12-07'), trainLeg(4, 1, 2, '2026-12-07')];
    expect(collectTransferTargets(journeys, names, 2)).toEqual([
      { serviceDate: '2026-12-07', hub: '乙' },
    ]);
  });
});

describe('discoverTransferSegments', () => {
  const names = (id: number) => ['甲站', '乙站', '丙站', '丁站', '戊站'][id] || '';

  it('逐个换乘站补全换乘段，跳过查询起点', async () => {
    const store = open(tempDb());
    await store.write('2026-12-08', timetable('2026-12-08', dayBlocks));
    const journeys = [new Journey(), new Journey()];
    journeys[0].legs = [
      trainLeg(1, 0, 1, '2026-12-07'),
      trainLeg(2, 1, 2, '2026-12-08'),
    ];
    journeys[1].legs = [
      trainLeg(3, 0, 4, '2026-12-07'),
      trainLeg(4, 4, 2, '2026-12-08'),
    ];
    const queried: string[][] = [];
    const outcome = await discoverTransferSegments({
      to: '丙站',
      journeys,
      stationName: names,
      exclude: ['甲站'],
      maxHubs: 2,
      perHubBudget: 1,
      bridge: BRIDGE,
      store,
      runtimeDir: '/tmp/unused',
      discover: async (_date, stationNames) => {
        queried.push(stationNames);
        if (stationNames[0] === '乙站') {
          return {
            queried: 1,
            trains: [
              { code: 'G21', trainNo: '24000G21', from: '乙站', to: '丙站', stopLines: [] },
            ],
            byStationName: new Map([
              ['乙站', new Set(['G21'])],
              ['丙站', new Set(['G21'])],
            ]),
          };
        }
        return {
          queried: 1,
          trains: [
            { code: 'G31', trainNo: '24000G31', from: '戊站', to: '丙站', stopLines: [] },
          ],
          byStationName: new Map([
            ['戊站', new Set(['G31'])],
            ['丙站', new Set(['G31'])],
          ]),
        };
      },
      fetchStops: async (trainNo) => trainNo === '24000G21'
        ? ['乙站\t11:00\t11:00', '丙站\t13:00\t13:00']
        : ['戊站\t09:00\t09:00', '丙站\t12:00\t12:00'],
    });
    expect(queried).toEqual([['乙站', '丙站'], ['戊站', '丙站']]);
    expect(outcome.changed).toBe(true);
    expect(outcome.results).toHaveLength(2);
    expect(outcome.results.map((r) => r.created)).toEqual([1, 1]);
    const text = store.read('2026-12-08')?.text || '';
    expect(text).toContain('G21');
    expect(text).toContain('G31');
  });

  it('预算为 0 时不发起任何大屏请求', async () => {
    const store = open(tempDb());
    await store.write('2026-12-08', timetable('2026-12-08', dayBlocks));
    let queried = 0;
    const journeys = [new Journey()];
    journeys[0].legs = [
      trainLeg(1, 0, 1, '2026-12-08'),
      trainLeg(2, 1, 2, '2026-12-08'),
    ];
    const outcome = await discoverTransferSegments({
      to: '丙站',
      journeys,
      stationName: names,
      perHubBudget: 0,
      bridge: BRIDGE,
      store,
      runtimeDir: '/tmp/unused',
      discover: async () => {
        queried++;
        return { queried: 1, trains: [], byStationName: new Map() };
      },
    });
    expect(queried).toBe(0);
    expect(outcome.changed).toBe(false);
  });
});
