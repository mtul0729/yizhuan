/** 逐车开行状态：同日覆盖、Unknown 负缓存、快照版本失效与过期清理。 */
import { afterEach, describe, expect, it } from 'bun:test';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { SqliteServiceStatusStore } from '../src/server/serviceStatusStore';
import { SqliteSnapshotStore } from '../src/server/snapshotStore';
import { RunStatus } from '../src/types';

const dirs: string[] = [];
const stores: SqliteServiceStatusStore[] = [];
const snapshots: SqliteSnapshotStore[] = [];

function tempDir(): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'train-transfer-service-status-'));
  dirs.push(dir);
  return dir;
}

function openStore(dir: string): SqliteServiceStatusStore {
  const store = new SqliteServiceStatusStore(path.join(dir, 'snapshots.db'));
  stores.push(store);
  return store;
}

function openSnapshots(dir: string): SqliteSnapshotStore {
  const store = new SqliteSnapshotStore(path.join(dir, 'snapshots.db'));
  snapshots.push(store);
  return store;
}

function timetable(trainCode: string): string {
  return [
    '离线数据版本：test',
    '开行日期：2026/12/07',
    '共计1趟',
    '',
    trainCode, '甲站\t08:00\t08:00', '乙站\t10:00\t10:00', '',
  ].join('\n');
}

afterEach(() => {
  while (stores.length > 0) stores.pop()?.close();
  while (snapshots.length > 0) snapshots.pop()?.close();
  while (dirs.length > 0) fs.rmSync(dirs.pop() as string, { recursive: true, force: true });
});

describe('SqliteServiceStatusStore', () => {
  it('按车次与服务日覆盖状态，Unknown 带尝试次数落库', async () => {
    const store = openStore(tempDir());
    await store.write({
      trainCode: 'G1',
      serviceDate: '2026-12-07',
      status: RunStatus.Running,
      checkedAt: 1000,
      source: '12306',
    });
    expect(await store.read('G1', '2026-12-07')).toMatchObject({
      trainCode: 'G1',
      serviceDate: '2026-12-07',
      status: RunStatus.Running,
      checkedAt: 1000,
      source: '12306',
    });

    await store.write({
      trainCode: 'G1',
      serviceDate: '2026-12-07',
      status: RunStatus.Stopped,
      checkedAt: 2000,
      source: '12306',
    });
    await store.write({
      trainCode: 'G2',
      serviceDate: '2026-12-07',
      status: RunStatus.Unknown,
      checkedAt: 3000,
      source: '12306',
      attempts: 2,
      lastAttemptAt: 3000,
    });

    expect((await store.read('G1', '2026-12-07'))?.status).toBe(RunStatus.Stopped);
    expect(await store.read('G2', '2026-12-07')).toMatchObject({
      status: RunStatus.Unknown,
      attempts: 2,
      lastAttemptAt: 3000,
    });
  });

  it('批量写入在同一事务里完成', async () => {
    const store = openStore(tempDir());
    const written = await store.writeMany([
      {
        trainCode: 'G1',
        serviceDate: '2026-12-07',
        status: RunStatus.Running,
        checkedAt: 1000,
        source: '12306',
      },
      {
        trainCode: 'D2',
        serviceDate: '2026-12-07',
        status: RunStatus.Stopped,
        checkedAt: 1000,
        source: '12306',
      },
      {
        trainCode: 'bad/date',
        serviceDate: '2026-02-30',
        status: RunStatus.Running,
        checkedAt: 1000,
        source: '12306',
      },
    ]);
    expect(written).toBe(2);
    expect((await store.read('G1', '2026-12-07'))?.status).toBe(RunStatus.Running);
    expect((await store.read('D2', '2026-12-07'))?.status).toBe(RunStatus.Stopped);
  });

  it('快照正文变化后旧状态失效，相同正文不提升 revision', async () => {
    const dir = tempDir();
    const snapshot = openSnapshots(dir);
    const store = openStore(dir);
    const first = await snapshot.write('2026-12-07', timetable('G1'));
    expect(first.revision).toBe(1);
    await store.write({
      trainCode: 'G1',
      serviceDate: '2026-12-07',
      status: RunStatus.Running,
      checkedAt: 1000,
      source: '12306',
    });
    expect((await store.read('G1', '2026-12-07'))?.status).toBe(RunStatus.Running);

    const unchanged = await snapshot.write('2026-12-07', timetable('G1'));
    expect(unchanged.revision).toBe(1);
    expect((await store.read('G1', '2026-12-07'))?.status).toBe(RunStatus.Running);

    const changed = await snapshot.write('2026-12-07', timetable('G2'));
    expect(changed.revision).toBe(2);
    expect(await store.read('G1', '2026-12-07')).toBeNull();
  });

  it('批量读取只返回当前快照版本的状态', async () => {
    const store = openStore(tempDir());
    for (const code of ['G1', 'G2', 'G3']) {
      await store.write({
        trainCode: code,
        serviceDate: '2026-12-07',
        status: code === 'G2' ? RunStatus.Stopped : RunStatus.Running,
        checkedAt: 1000,
        source: '12306',
      });
    }
    const rows = await store.readMany(['G1', 'G2', 'G4'], '2026-12-07');
    expect(Array.from(rows.keys())).toEqual(['G1', 'G2']);
    expect(rows.get('G2')?.status).toBe(RunStatus.Stopped);
  });

  it('历史状态按核验时间清理', async () => {
    const store = openStore(tempDir());
    await store.write({
      trainCode: 'G1',
      serviceDate: '2026-12-07',
      status: RunStatus.Running,
      checkedAt: 1000,
      source: '12306',
    });
    await store.write({
      trainCode: 'G2',
      serviceDate: '2026-12-07',
      status: RunStatus.Stopped,
      checkedAt: 5000,
      source: '12306',
    });

    expect(store.prune(3000)).toBe(1);
    expect(await store.read('G1', '2026-12-07')).toBeNull();
    expect((await store.read('G2', '2026-12-07'))?.status).toBe(RunStatus.Stopped);
  });

  it('低优先级来源不能覆盖 12306，Unknown 也不能洗白停运', async () => {
    const store = openStore(tempDir());
    await store.write({
      trainCode: 'G1',
      serviceDate: '2026-12-07',
      status: RunStatus.Stopped,
      checkedAt: 1000,
      source: 'lulutong',
    });
    expect(await store.read('G1', '2026-12-07')).toMatchObject({
      status: RunStatus.Stopped,
      source: 'lulutong',
      sourcePriority: 20,
    });

    await store.write({
      trainCode: 'G1',
      serviceDate: '2026-12-07',
      status: RunStatus.Unknown,
      checkedAt: 2000,
      source: '12306',
      attempts: 1,
    });
    expect(await store.read('G1', '2026-12-07')).toMatchObject({
      status: RunStatus.Stopped,
      source: 'lulutong',
      checkedAt: 1000,
    });

    await store.write({
      trainCode: 'G1',
      serviceDate: '2026-12-07',
      status: RunStatus.Running,
      checkedAt: 3000,
      source: '12306',
    });
    expect(await store.read('G1', '2026-12-07')).toMatchObject({
      status: RunStatus.Running,
      source: '12306',
      sourcePriority: 100,
    });

    await store.write({
      trainCode: 'G1',
      serviceDate: '2026-12-07',
      status: RunStatus.Stopped,
      checkedAt: 4000,
      source: 'lulutong',
    });
    expect(await store.read('G1', '2026-12-07')).toMatchObject({
      status: RunStatus.Running,
      source: '12306',
      checkedAt: 3000,
    });
  });
});
