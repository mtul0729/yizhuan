/** 空闲预建：按窗口与预算补快照，失败只记账，停止后不再触发。 */
import { afterEach, describe, expect, it } from 'bun:test';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { SqliteSnapshotStore } from '../src/server/snapshotStore';
import { SnapshotPrewarmer } from '../src/server/prewarm';
import { SnapshotLedger } from '../src/server/snapshotLedger';
import type { UpdateOutcome } from '../src/types';
import { NodeBridge } from './nodeBridge';

const tempDirs: string[] = [];
const stores: SqliteSnapshotStore[] = [];

function makeTempDir(): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'train-transfer-prewarm-'));
  tempDirs.push(dir);
  return dir;
}

function snapshotText(serviceDate: string): string {
  return [
    '离线数据版本：prewarm-test',
    '开行日期：' + serviceDate.replace(/-/g, '/'),
    '共计1趟',
    '',
    'G1',
    '甲站\t08:00\t08:00',
    '乙站\t09:00\t09:00',
    '',
  ].join('\n');
}

function makePrewarmer(
  dir: string,
  options: {
    budget?: number;
    days?: number;
    initialDelayMs?: number;
    keepPastDays?: number;
    keepFutureDays?: number;
    keepMinSnapshots?: number;
    materialize?: (serviceDate: string) => Promise<UpdateOutcome>;
  } = {},
) {
  const bridge = new NodeBridge();
  const dbPath = path.join(dir, 'snapshots.db');
  const store = new SqliteSnapshotStore(dbPath);
  stores.push(store);
  const prewarmer = new SnapshotPrewarmer({
    bridge,
    dataDir: dir,
    cacheDir: path.join(dir, 'cache'),
    ledgerPath: dbPath,
    days: options.days ?? 1,
    budget: options.budget ?? 2,
    keepPastDays: options.keepPastDays,
    keepFutureDays: options.keepFutureDays,
    keepMinSnapshots: options.keepMinSnapshots,
    initialDelayMs: options.initialDelayMs ?? 0,
    today: () => '2026-12-05',
    materialize: options.materialize || (async (serviceDate) => {
      await store.write(serviceDate, snapshotText(serviceDate), {
        trainCount: 1,
        dataVersion: 'prewarm-test',
      });
      return {
        success: true,
        message: '',
        trainCount: 1,
        stationCount: 2,
        newStations: 0,
        tempTrains: 0,
        version: 'prewarm-test',
        serviceDate,
      };
    }),
  });
  return { prewarmer, store };
}

afterEach(() => {
  while (stores.length > 0) stores.pop()?.close();
  while (tempDirs.length > 0) {
    const dir = tempDirs.pop();
    if (dir) fs.rmSync(dir, { recursive: true, force: true });
  }
});

describe('空闲预建', () => {
  it('按窗口与预算生成快照，第二次继续补剩余日期', async () => {
    const dir = makeTempDir();
    const { prewarmer, store } = makePrewarmer(dir, { days: 1, budget: 2 });

    const first = await prewarmer.runOnce();
    expect(first).not.toBeNull();
    expect(first!.refreshed).toEqual(['2026-12-05', '2026-12-06']);
    expect(await store.list()).toHaveLength(2);

    const second = await prewarmer.runOnce();
    expect(second).not.toBeNull();
    expect(second!.refreshed).toEqual(['2026-12-04', '2026-12-03']);
    expect(await store.list()).toHaveLength(4);
  });

  it('上一轮未结束时并发调用直接跳过', async () => {
    const dir = makeTempDir();
    const { prewarmer, store } = makePrewarmer(dir, {
      days: 0,
      budget: 1,
      materialize: async (serviceDate) => {
        await new Promise((resolve) => setTimeout(resolve, 20));
        await store.write(serviceDate, snapshotText(serviceDate), { trainCount: 1 });
        return {
          success: true,
          message: '',
          trainCount: 1,
          stationCount: 2,
          newStations: 0,
          tempTrains: 0,
          version: 'prewarm-test',
          serviceDate,
        };
      },
    });

    const [first, second] = await Promise.all([
      prewarmer.runOnce(),
      prewarmer.runOnce(),
    ]);
    expect(first).not.toBeNull();
    expect(second).toBeNull();
    expect(await store.list()).toHaveLength(1);
  });

  it('stop 之后不再触发定时预建', async () => {
    const dir = makeTempDir();
    let calls = 0;
    const { prewarmer } = makePrewarmer(dir, {
      budget: 0,
      initialDelayMs: 10,
      materialize: async (serviceDate) => {
        calls++;
        return {
          success: true,
          message: '',
          trainCount: 1,
          stationCount: 2,
          newStations: 0,
          tempTrains: 0,
          version: 'prewarm-test',
          serviceDate,
        };
      },
    });
    prewarmer.start();
    prewarmer.stop();
    await new Promise((resolve) => setTimeout(resolve, 40));
    expect(calls).toBe(0);
  });

  it('默认清理过去的旧快照，但远期快照全部保留', async () => {
    const dir = makeTempDir();
    const { prewarmer, store } = makePrewarmer(dir, {
      budget: 0,
      days: 0,
      keepPastDays: 3,
    });
    await store.write('2026-01-01', snapshotText('2026-01-01'), { trainCount: 1 });
    await store.write('2026-12-20', snapshotText('2026-12-20'), { trainCount: 1 });
    await store.write('2026-12-08', snapshotText('2026-12-08'), { trainCount: 1 });
    const ledgerPath = path.join(dir, 'snapshots.db');
    const ledger = new SnapshotLedger(ledgerPath);
    for (const serviceDate of ['2026-01-01', '2026-12-08', '2026-12-20']) {
      ledger.saveDay({
        serviceDate,
        status: 'ok',
        source: 'test',
        dataVersion: 'test',
        trainCount: 1,
        fetchedAt: new Date().toISOString(),
        error: '',
      });
    }
    ledger.close();

    const report = await prewarmer.runOnce();
    expect(report).not.toBeNull();
    expect((await store.list()).map((entry) => entry.serviceDate)).toEqual([
      '2026-12-08',
      '2026-12-20',
    ]);

    const after = new SnapshotLedger(ledgerPath);
    const days = after.listDays().map((day) => day.serviceDate);
    after.close();
    expect(days).toEqual(['2026-12-08', '2026-12-20']);
  });

  it('显式设置未来窗口时只清理窗口外的远期快照', async () => {
    const dir = makeTempDir();
    const { prewarmer, store } = makePrewarmer(dir, {
      budget: 0,
      days: 0,
      keepPastDays: 3,
      keepFutureDays: 10,
    });
    for (const serviceDate of ['2026-01-01', '2026-12-08', '2026-12-20', '2026-12-25']) {
      await store.write(serviceDate, snapshotText(serviceDate), { trainCount: 1 });
    }
    const ledgerPath = path.join(dir, 'snapshots.db');
    const ledger = new SnapshotLedger(ledgerPath);
    for (const serviceDate of ['2026-01-01', '2026-12-08', '2026-12-20', '2026-12-25']) {
      ledger.saveDay({
        serviceDate,
        status: 'ok',
        source: 'test',
        dataVersion: 'test',
        trainCount: 1,
        fetchedAt: new Date().toISOString(),
        error: '',
      });
    }
    ledger.close();

    const report = await prewarmer.runOnce();
    expect(report).not.toBeNull();
    // 12-20 在窗口外被删；12-25 是最新一份，受 keepMin 保护。
    expect((await store.list()).map((entry) => entry.serviceDate)).toEqual([
      '2026-12-08',
      '2026-12-25',
    ]);

    const after = new SnapshotLedger(ledgerPath);
    const days = after.listDays().map((day) => day.serviceDate);
    after.close();
    expect(days).toEqual(['2026-12-08', '2026-12-25']);
  });

  it('即使所有快照都早于保留窗口，也至少保留最新一份', async () => {
    const dir = makeTempDir();
    const { prewarmer, store } = makePrewarmer(dir, {
      budget: 0,
      days: 0,
      keepPastDays: 3,
    });
    await store.write('2025-01-01', snapshotText('2025-01-01'), { trainCount: 1 });
    const ledgerPath = path.join(dir, 'snapshots.db');
    const ledger = new SnapshotLedger(ledgerPath);
    ledger.saveDay({
      serviceDate: '2025-01-01',
      status: 'ok',
      source: 'test',
      dataVersion: 'test',
      trainCount: 1,
      fetchedAt: new Date().toISOString(),
      error: '',
    });
    ledger.close();

    const report = await prewarmer.runOnce();
    expect(report).not.toBeNull();
    expect((await store.list()).map((entry) => entry.serviceDate)).toEqual(['2025-01-01']);

    const after = new SnapshotLedger(ledgerPath);
    const days = after.listDays().map((day) => day.serviceDate);
    after.close();
    expect(days).toEqual(['2025-01-01']);
  });
});
