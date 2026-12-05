/** 同步提交：快照正文、逐车状态、车次身份与账本必须同事务落库。 */
import { afterEach, describe, expect, it } from 'bun:test';
import type { Database } from 'bun:sqlite';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { RunStatus } from '../src/types';
import { SqliteIdentityStore } from '../src/server/identityStore';
import { SqliteServiceStatusStore } from '../src/server/serviceStatusStore';
import { StagedSnapshotCommit } from '../src/server/snapshotCommit';
import { SnapshotLedger, type ServiceDayRow } from '../src/server/snapshotLedger';
import { SqliteSnapshotStore } from '../src/server/snapshotStore';
import { openSnapshotsDb } from '../src/server/snapshotsDb';

const NOW = Date.parse('2026-11-30T08:00:00Z');
const SERVICE_DATE = '2026-12-05';
const TRAIN_NO = '24000000G10L';
const dirs: string[] = [];
const open: Database[] = [];

function setup(): {
  db: Database;
  store: SqliteSnapshotStore;
  ledger: SnapshotLedger;
  status: SqliteServiceStatusStore;
  identity: SqliteIdentityStore;
  staged: StagedSnapshotCommit;
} {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'train-transfer-commit-'));
  dirs.push(dir);
  const db = openSnapshotsDb(path.join(dir, 'snapshots.db'));
  open.push(db);
  const store = new SqliteSnapshotStore(db);
  const ledger = new SnapshotLedger(db);
  const status = new SqliteServiceStatusStore(db);
  const identity = new SqliteIdentityStore(db);
  ledger.enqueue(SERVICE_DATE, 100, NOW);
  ledger.claimDue(1, NOW);
  const staged = new StagedSnapshotCommit({
    db,
    serviceDate: SERVICE_DATE,
    store,
    status,
    identity,
  });
  return { db, store, ledger, status, identity, staged };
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

function dayRow(): ServiceDayRow {
  return {
    serviceDate: SERVICE_DATE,
    status: 'ok',
    source: 'lulutong',
    dataVersion: 'test',
    trainCount: 1,
    fetchedAt: new Date(NOW).toISOString(),
    error: '',
  };
}

async function stageAll(
  staged: StagedSnapshotCommit,
): Promise<void> {
  await staged.writer.write(SERVICE_DATE, timetable(SERVICE_DATE), {
    trainCount: 1,
    dataVersion: 'test',
    source: 'lulutong',
  });
  await staged.identityWriter.writeTrains([{
    trainCode: 'G1',
    serviceDate: SERVICE_DATE,
    trainNo: TRAIN_NO,
    checkedAt: NOW,
    source: '12306-station-board',
  }]);
  await staged.statusWriter.write({
    trainCode: 'G1',
    serviceDate: SERVICE_DATE,
    status: RunStatus.Running,
    checkedAt: NOW,
    source: '12306',
    // 更新器拿到的暂存 revision 不可信，提交时必须以落库后的为准。
    snapshotRevision: 0,
  });
}

afterEach(() => {
  while (open.length > 0) open.pop()!.close();
  while (dirs.length > 0) fs.rmSync(dirs.pop() as string, { recursive: true, force: true });
});

describe('StagedSnapshotCommit', () => {
  it('一个事务提交快照、身份、状态与账本', async () => {
    const { store, ledger, status, staged } = setup();
    await stageAll(staged);
    expect(store.has(SERVICE_DATE)).toBe(false);

    const meta = staged.commit(ledger, dayRow(), NOW);
    expect(meta?.revision).toBe(1);
    expect(meta?.trainCount).toBe(1);
    const stored = store.read(SERVICE_DATE);
    expect(stored?.text).toContain('@train_no ' + TRAIN_NO);

    const record = await status.read('G1', SERVICE_DATE);
    expect(record?.status).toBe(RunStatus.Running);
    expect(record?.snapshotRevision).toBe(1);
    expect(record?.trainNo).toBe(TRAIN_NO);
    expect(ledger.getDay(SERVICE_DATE)?.status).toBe('ok');
    expect(ledger.getJob(SERVICE_DATE)?.state).toBe('done');

    // 身份补写不算排班变化，版本不因 @train_no 再升一级。
    expect(store.read(SERVICE_DATE)?.revision).toBe(1);
  });

  it('账本写入失败时正文、状态与身份一起回滚', async () => {
    const { db, store, ledger, status, staged } = setup();
    await stageAll(staged);
    const original = ledger.saveDay.bind(ledger);
    ledger.saveDay = () => {
      throw new Error('ledger down');
    };

    expect(() => staged.commit(ledger, dayRow(), NOW)).toThrow('ledger down');
    expect(store.has(SERVICE_DATE)).toBe(false);
    expect(await status.read('G1', SERVICE_DATE)).toBeNull();
    const identities = db.query('SELECT COUNT(*) AS n FROM train_identity').get() as { n: number };
    expect(identities.n).toBe(0);
    expect(ledger.getJob(SERVICE_DATE)?.state).toBe('running');

    ledger.saveDay = original;
  });

  it('手动更新可以只提交快照、状态与身份', async () => {
    const { store, ledger, status, staged } = setup();
    await stageAll(staged);
    staged.commitSnapshot();
    expect(store.has(SERVICE_DATE)).toBe(true);
    expect((await status.read('G1', SERVICE_DATE))?.snapshotRevision).toBe(1);
    // 没有账本行，任务保持 running，由手动 update 自己管理。
    expect(ledger.getDay(SERVICE_DATE)).toBeNull();
    expect(ledger.getJob(SERVICE_DATE)?.state).toBe('running');
  });
});
