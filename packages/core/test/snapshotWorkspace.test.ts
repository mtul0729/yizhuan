/** 快照工作区：共享连接、事务回滚与同步器复用。 */
import { afterEach, describe, expect, it } from 'bun:test';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { SnapshotWorkspace } from '../src/server/snapshotWorkspace';
import type { UpdateOutcome } from '../src/types';
import { emptyUpdateOutcome } from '../src/types';
import { NodeBridge } from './nodeBridge';

const dirs: string[] = [];

function tempDir(): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'train-transfer-workspace-'));
  dirs.push(dir);
  return dir;
}

function timetable(serviceDate: string): string {
  return [
    '离线数据版本：test',
    '开行日期：' + serviceDate.replace(/-/g, '/'),
    '共计1趟',
    '',
    'G1',
    '甲站\t08:00\t08:00',
    '乙站\t10:00\t10:00',
    '',
  ].join('\n');
}

function success(serviceDate: string): UpdateOutcome {
  return {
    ...emptyUpdateOutcome(),
    success: true,
    message: 'ok',
    trainCount: 1,
    stationCount: 2,
    version: 'test',
    serviceDate,
  };
}

afterEach(() => {
  while (dirs.length > 0) fs.rmSync(dirs.pop() as string, { recursive: true, force: true });
});

describe('SnapshotWorkspace', () => {
  it('多个 store 共用连接，事务失败时一起回滚', () => {
    const workspace = new SnapshotWorkspace({
      path: path.join(tempDir(), 'snapshots.db'),
    });
    const serviceDate = '2026-01-10';
    try {
      expect(() => workspace.transaction(() => {
        workspace.snapshots.writeSync(serviceDate, timetable(serviceDate));
        workspace.cache.set('test', 'key', { ok: true }, 60_000);
        throw new Error('rollback');
      })).toThrow('rollback');
      expect(workspace.snapshots.has(serviceDate)).toBe(false);
      expect(workspace.cache.get('test', 'key')).toBeNull();

      workspace.transaction(() => {
        workspace.snapshots.writeSync(serviceDate, timetable(serviceDate));
        workspace.cache.set('test', 'key', { ok: true }, 60_000);
      });
      expect(workspace.snapshots.has(serviceDate)).toBe(true);
      expect(workspace.cache.get('test', 'key')).toEqual({ ok: true });
    } finally {
      workspace.close();
    }
  });

  it('同步器复用工作区连接，关闭同步器不释放共享连接', async () => {
    const dir = tempDir();
    const now = () => Date.parse('2026-01-10T00:00:00Z');
    const workspace = new SnapshotWorkspace({
      path: path.join(dir, 'snapshots.db'),
      now,
    });
    const serviceDate = '2026-01-10';
    const sync = workspace.createSynchronizer({
      bridge: new NodeBridge(),
      dataDir: dir,
      cacheDir: path.join(dir, 'cache'),
      now,
      materialize: async (date) => {
        await workspace.snapshots.write(date, timetable(date));
        return success(date);
      },
    });
    try {
      await sync.enqueue(serviceDate, 0);
      const report = await sync.run(1);
      expect(report.refreshed).toContain(serviceDate);
      expect(workspace.snapshots.has(serviceDate)).toBe(true);
      expect(workspace.ledger.listDays().some((day) => day.serviceDate === serviceDate))
        .toBe(true);

      sync.close();
      expect(workspace.ledger.listDays().length).toBeGreaterThan(0);
    } finally {
      workspace.close();
    }
    expect(() => workspace.db.query('SELECT 1').get()).toThrow();
    workspace.close();
  });
});
