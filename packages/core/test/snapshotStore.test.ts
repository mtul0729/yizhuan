/** SQLite 快照仓库：排序、覆盖、窗口过滤、清理与非法日期。 */
import { afterEach, describe, expect, it } from 'bun:test';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { Database } from 'bun:sqlite';
import { SqliteSnapshotStore } from '../src/server/snapshotStore';

const dirs: string[] = [];
const stores: SqliteSnapshotStore[] = [];

function tempDir(): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'yizhuan-snapshots-'));
  dirs.push(dir);
  return dir;
}

function openStore(dir: string): SqliteSnapshotStore {
  const store = new SqliteSnapshotStore(path.join(dir, 'snapshots.db'));
  stores.push(store);
  return store;
}

function timetable(serviceDate: string, trainCodes: string[]): string {
  const lines = [
    '离线数据版本：test',
    '开行日期：' + serviceDate.replace(/-/g, '/'),
    '共计' + trainCodes.length + '趟',
    '',
  ];
  for (let i = 0; i < trainCodes.length; i++) {
    lines.push(trainCodes[i], '甲站\t08:00\t08:00', '乙站\t10:00\t10:00', '');
  }
  return lines.join('\n');
}

afterEach(() => {
  while (stores.length > 0) stores.pop()?.close();
  while (dirs.length > 0) fs.rmSync(dirs.pop() as string, { recursive: true, force: true });
});

describe('SqliteSnapshotStore', () => {
  it('乱序写入后按服务日排序，只生成一个数据库', async () => {
    const dir = tempDir();
    const store = openStore(dir);
    await store.write('2026-12-05', timetable('2026-12-05', ['G5']));
    await store.write('2026-12-03', timetable('2026-12-03', ['G3']));

    expect(store.list().map((entry) => entry.serviceDate)).toEqual([
      '2026-12-03',
      '2026-12-05',
    ]);
    expect(store.list().map((entry) => entry.trainCount)).toEqual([1, 1]);
    expect(fs.existsSync(path.join(dir, 'snapshots.db'))).toBe(true);
    expect(fs.existsSync(path.join(dir, '时刻表索引.txt'))).toBe(false);
    expect(fs.readdirSync(dir).filter((name) => /^时刻表-\d{4}-\d{2}-\d{2}\.txt$/.test(name)))
      .toEqual([]);
  });

  it('同一服务日覆盖正文与车次数，不产生重复行', async () => {
    const dir = tempDir();
    const store = openStore(dir);
    await store.write('2026-12-05', timetable('2026-12-05', ['G5']));
    await store.write('2026-12-05', timetable('2026-12-05', ['G5', 'D6', 'K7']), {
      trainCount: 3,
    });

    expect(store.list().length).toBe(1);
    expect(store.list()[0].trainCount).toBe(3);
    expect(store.read('2026-12-05')?.text).toContain('K7');
    expect(store.read('2026-12-05')?.text).toContain('共计3趟');
  });

  it('写入正文时同步写入结构化车次与停站', async () => {
    const dir = tempDir();
    const store = openStore(dir);
    await store.write('2026-12-05', timetable('2026-12-05', ['G5']));

    const db = new Database(path.join(dir, 'snapshots.db'), { readonly: true });
    try {
      const schedule = db.query(
        'SELECT train_code, revision FROM train_schedule WHERE service_date = ?',
      ).get('2026-12-05') as { train_code: string; revision: number };
      expect(schedule.train_code).toBe('G5');
      expect(schedule.revision).toBe(1);
      const stops = db.query(`
        SELECT station_name, arrival_minutes, departure_minutes
        FROM train_stop WHERE service_date = ? ORDER BY stop_sequence
      `).all('2026-12-05') as Array<{
        station_name: string;
        arrival_minutes: number;
        departure_minutes: number;
      }>;
      expect(stops).toEqual([
        { station_name: '甲站', arrival_minutes: 480, departure_minutes: 480 },
        { station_name: '乙站', arrival_minutes: 600, departure_minutes: 600 },
      ]);
    } finally {
      db.close();
    }
  });

  it('车次数从表头读取；空内容或 0 车次拒绝写入', async () => {
    const dir = tempDir();
    const store = openStore(dir);
    const written = await store.write('2026-12-05', timetable('2026-12-05', ['G5', 'D6']));
    expect(written.trainCount).toBe(2);

    await expect(store.write('2026-12-06', '  ')).rejects.toThrow('快照内容为空');
    await expect(store.write('2026-12-06', timetable('2026-12-06', [])))
      .rejects.toThrow('没有车次');
    expect(store.has('2026-12-06')).toBe(false);
    expect(store.list().length).toBe(1);
  });

  it('readWindow 严格按闭区间过滤，nearest 取最近日期', async () => {
    const dir = tempDir();
    const store = openStore(dir);
    for (const date of ['2026-12-03', '2026-12-05', '2026-12-09']) {
      await store.write(date, timetable(date, ['G1']));
    }

    expect((await store.readWindow('2026-12-04', '2026-12-06'))
      .map((record) => record.serviceDate)).toEqual(['2026-12-05']);
    expect((await store.nearest('2026-12-07'))?.serviceDate).toBe('2026-12-05');
    expect((await store.nearest('2026-12-08'))?.serviceDate).toBe('2026-12-09');
  });

  it('prune 只保留最新 keep 份', async () => {
    const dir = tempDir();
    const store = openStore(dir);
    for (const date of ['2026-12-03', '2026-12-04', '2026-12-05']) {
      await store.write(date, timetable(date, ['G1']));
    }

    expect(store.prune(1)).toEqual(['2026-12-03', '2026-12-04']);
    expect(store.list().map((entry) => entry.serviceDate)).toEqual(['2026-12-05']);
    const db = new Database(path.join(dir, 'snapshots.db'), { readonly: true });
    const rows = db.query(
      'SELECT DISTINCT service_date FROM station_departure ORDER BY service_date',
    ).all() as Array<{ service_date: string }>;
    expect(rows.map((row) => row.service_date)).toEqual(['2026-12-05']);
    db.close();
  });

  it('非法日期拒绝读写', async () => {
    const dir = tempDir();
    const store = openStore(dir);
    await expect(store.write('2026-02-30', timetable('2026-02-30', ['G1'])))
      .rejects.toThrow('服务日不合法');
    expect(store.read('2026-02-30')).toBeNull();
    expect(store.has('2026-02-30')).toBe(false);
    expect(await store.readWindow('2026-12-05', '2026-12-03')).toEqual([]);
  });
});
