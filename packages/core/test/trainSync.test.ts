/** 单趟局部同步：补齐、更新、跳过与不覆盖本地完整数据。 */
import { afterEach, describe, expect, it } from 'bun:test';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import type { PlatformBridge } from '../src/bridge';
import { SqliteSnapshotStore } from '../src/server/snapshotStore';
import { SqliteTrainOverrideStore } from '../src/server/trainOverrideStore';
import { syncTrainStops } from '../src/server/trainSync';

const dirs: string[] = [];
const closers: Array<() => void> = [];

function tempDb(): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'train-transfer-train-sync-'));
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

const BRIDGE = {} as unknown as PlatformBridge;

afterEach(() => {
  while (closers.length > 0) closers.pop()?.();
  while (dirs.length > 0) fs.rmSync(dirs.pop() as string, { recursive: true, force: true });
});

describe('syncTrainStops', () => {
  it('补齐缺失车次并落到覆盖表', async () => {
    const dbPath = tempDb();
    const store = open(dbPath);
    await store.write('2026-12-07', timetable('2026-12-07', [
      'G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00',
    ]));
    const result = await syncTrainStops({
      serviceDate: '2026-12-07',
      trainCode: 'G9',
      trainNo: '240000G9',
      bridge: BRIDGE,
      store,
      fetchStops: async () => [
        '甲站\t12:00\t12:00',
        '丁站\t13:00\t13:00',
        '乙站\t14:00\t14:00',
      ],
    });
    expect(result.action).toBe('created');
    expect(result.stops).toBe(3);
    expect(store.read('2026-12-07')?.text).toContain('G9\n甲站\t12:00\t12:00');

    const overrides = new SqliteTrainOverrideStore(dbPath);
    closers.push(() => overrides.close());
    expect(overrides.count('2026-12-07')).toBe(1);
  });

  it('停站与本地一致时不写覆盖', async () => {
    const dbPath = tempDb();
    const store = open(dbPath);
    await store.write('2026-12-07', timetable('2026-12-07', [
      'G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00',
    ]));
    const result = await syncTrainStops({
      serviceDate: '2026-12-07',
      trainCode: 'G1',
      trainNo: '240000G1',
      bridge: BRIDGE,
      store,
      fetchStops: async () => ['甲站\t08:00\t08:00', '乙站\t10:00\t10:00'],
    });
    expect(result.action).toBe('unchanged');
    const overrides = new SqliteTrainOverrideStore(dbPath);
    closers.push(() => overrides.close());
    expect(overrides.count('2026-12-07')).toBe(0);
  });

  it('时刻变化时只更新该车次覆盖', async () => {
    const dbPath = tempDb();
    const store = open(dbPath);
    await store.write('2026-12-07', timetable('2026-12-07', [
      'G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00',
    ]));
    const result = await syncTrainStops({
      serviceDate: '2026-12-07',
      trainCode: 'G1',
      trainNo: '240000G1',
      bridge: BRIDGE,
      store,
      fetchStops: async () => ['甲站\t08:10\t08:10', '乙站\t10:10\t10:10'],
    });
    expect(result).toMatchObject({ action: 'updated', revision: 1 });
    expect(store.read('2026-12-07')?.text).toContain('甲站\t08:10\t08:10');
    expect(store.read('2026-12-07')?.text).not.toContain('甲站\t08:00\t08:00');
  });

  it('站名只差后缀时沿用本地站名，不算变化', async () => {
    const dbPath = tempDb();
    const store = open(dbPath);
    await store.write('2026-12-07', timetable('2026-12-07', [
      'G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00',
    ]));
    const result = await syncTrainStops({
      serviceDate: '2026-12-07',
      trainCode: 'G1',
      trainNo: '240000G1',
      bridge: BRIDGE,
      store,
      fetchStops: async () => ['甲\t08:00\t08:00', '乙\t10:00\t10:00'],
    });
    expect(result.action).toBe('unchanged');
  });

  it('12306 返回停站明显偏少时保留本地', async () => {
    const dbPath = tempDb();
    const store = open(dbPath);
    await store.write('2026-12-07', timetable('2026-12-07', [
      'G7\n甲站\t08:00\t08:00\n乙站\t09:00\t09:00\n丙站\t10:00\t10:00\n' +
      '丁站\t11:00\t11:00\n戊站\t12:00\t12:00\n己站\t13:00\t13:00',
    ]));
    const result = await syncTrainStops({
      serviceDate: '2026-12-07',
      trainCode: 'G7',
      trainNo: '240000G7',
      bridge: BRIDGE,
      store,
      fetchStops: async () => ['甲站\t08:00\t08:00', '乙站\t09:00\t09:00'],
    });
    expect(result.action).toBe('skipped');
    expect(result.reason).toContain('保留本地');
    expect(store.read('2026-12-07')?.text).toContain('己站\t13:00\t13:00');
  });

  it('缺快照或缺 train_no 时跳过且不写库', async () => {
    const dbPath = tempDb();
    const store = open(dbPath);
    const missingDay = await syncTrainStops({
      serviceDate: '2026-12-08',
      trainCode: 'G1',
      trainNo: '240000G1',
      bridge: BRIDGE,
      store,
      fetchStops: async () => ['甲站\t08:00\t08:00', '乙站\t10:00\t10:00'],
    });
    expect(missingDay.action).toBe('skipped');

    await store.write('2026-12-07', timetable('2026-12-07', [
      'G1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00',
    ]));
    const missingIdentity = await syncTrainStops({
      serviceDate: '2026-12-07',
      trainCode: 'G1',
      bridge: BRIDGE,
      store,
      fetchStops: async () => ['甲站\t08:00\t08:00', '乙站\t10:00\t10:00'],
    });
    expect(missingIdentity.action).toBe('skipped');
    expect(missingIdentity.reason).toContain('train_no');
  });
});
