/** 按车次覆盖的落库、读取合并、索引重建与清理。 */
import { afterEach, describe, expect, it } from 'bun:test';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { Database } from 'bun:sqlite';
import { SqliteSnapshotStore } from '../src/server/snapshotStore';
import { SqliteStationDepartureStore } from '../src/server/stationDepartureStore';
import { SqliteTrainOverrideStore } from '../src/server/trainOverrideStore';

const dirs: string[] = [];
const closers: Array<() => void> = [];

function tempDb(): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'yizhuan-override-'));
  dirs.push(dir);
  return path.join(dir, 'snapshots.db');
}

function open(dbPath: string): SqliteSnapshotStore {
  const store = new SqliteSnapshotStore(dbPath);
  closers.push(() => store.close());
  return store;
}

function timetable(serviceDate: string): string {
  return [
    '离线数据版本：test',
    '开行日期：' + serviceDate.replace(/-/g, '/'),
    '共计2趟',
    '',
    'G1',
    '甲站\t08:00\t08:00',
    '乙站\t10:00\t10:00',
    '',
    'G2',
    '甲站\t09:00\t09:00',
    '丙站\t11:00\t11:00',
  ].join('\n');
}

function override(serviceDate: string, text: string, checkedAt = '2026-12-01T00:00:00.000Z') {
  return {
    serviceDate,
    trainCode: 'G9',
    trainNo: '240000G9',
    text,
    source: '12306',
    sourcePriority: 100,
    checkedAt,
    revision: 0,
  };
}

const BLOCK = 'G9\n甲站\t12:00\t12:00\n丁站\t13:00\t13:00\n乙站\t14:00\t14:00';

afterEach(() => {
  while (closers.length > 0) closers.pop()?.();
  while (dirs.length > 0) fs.rmSync(dirs.pop() as string, { recursive: true, force: true });
});

describe('SqliteTrainOverrideStore', () => {
  it('新增缺失车次后，读取正文与按站索引都能看到', async () => {
    const dbPath = tempDb();
    const store = open(dbPath);
    await store.write('2026-12-07', timetable('2026-12-07'));
    const result = store.writeTrainOverride(override('2026-12-07', BLOCK));
    expect(result).toEqual({ changed: true, revision: 1 });

    expect(store.read('2026-12-07')?.text).toContain('G9\n甲站\t12:00\t12:00\n丁站\t13:00\t13:00');
    expect((await store.readWindow('2026-12-07', '2026-12-07'))[0].text).toContain('G9');

    const station = new SqliteStationDepartureStore(dbPath);
    closers.push(() => station.close());
    const rows = station.query('丁', '2026-12-07', '2026-12-07').rows;
    expect(rows.map((row) => row.trainCode)).toEqual(['G9']);
  });

  it('覆盖写入后结构化表包含覆盖后的车次与停站', async () => {
    const dbPath = tempDb();
    const store = open(dbPath);
    await store.write('2026-12-07', timetable('2026-12-07'));
    store.writeTrainOverride(override('2026-12-07', BLOCK));

    const db = new Database(dbPath, { readonly: true });
    try {
      const stops = db.query(`
        SELECT station_name FROM train_stop
        WHERE service_date = ? AND train_code = ?
        ORDER BY stop_sequence
      `).all('2026-12-07', 'G9') as Array<{ station_name: string }>;
      expect(stops.map((stop) => stop.station_name)).toEqual(['甲站', '丁站', '乙站']);
    } finally {
      db.close();
    }
  });

  it('相同内容不升 revision，只刷新核验时间', async () => {
    const store = open(tempDb());
    await store.write('2026-12-07', timetable('2026-12-07'));
    const first = store.writeTrainOverride(override('2026-12-07', BLOCK));
    const second = store.writeTrainOverride(override(
      '2026-12-07',
      '\uFEFF' + BLOCK.replace(/\n/g, '\r\n') + '\r\n',
      '2026-12-01T00:05:00.000Z',
    ));
    expect(first.revision).toBe(1);
    expect(second).toEqual({ changed: false, revision: 1 });
  });

  it('内容变化才升 revision，并可删除回退', async () => {
    const store = open(tempDb());
    await store.write('2026-12-07', timetable('2026-12-07'));
    store.writeTrainOverride(override('2026-12-07', BLOCK));
    const changed = store.writeTrainOverride(override(
      '2026-12-07',
      'G9\n甲站\t12:10\t12:10\n丁站\t13:10\t13:10',
    ));
    expect(changed).toEqual({ changed: true, revision: 2 });

    expect(store.removeTrainOverride('2026-12-07', 'G9')).toBe(true);
    expect(store.read('2026-12-07')?.text).not.toContain('G9');
  });

  it('清理快照时一并删除覆盖', async () => {
    const dbPath = tempDb();
    const store = open(dbPath);
    await store.write('2026-12-06', timetable('2026-12-06'));
    await store.write('2026-12-07', timetable('2026-12-07'));
    store.writeTrainOverride(override('2026-12-06', BLOCK));
    expect(store.prune(1)).toEqual(['2026-12-06']);

    const overrides = new SqliteTrainOverrideStore(dbPath);
    closers.push(() => overrides.close());
    expect(overrides.count('2026-12-06')).toBe(0);
    expect(overrides.count('2026-12-07')).toBe(0);
  });
});
