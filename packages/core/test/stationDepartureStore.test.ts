/** 按站按日索引：正文解析、跨日期查询、停运标记与旧快照回填。 */
import { afterEach, describe, expect, it } from 'bun:test';
import { Database } from 'bun:sqlite';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { SqliteSnapshotStore } from '../src/server/snapshotStore';
import { SqliteStationDepartureStore } from '../src/server/stationDepartureStore';

const dirs: string[] = [];
const stores: Array<{ close(): void }> = [];

function tempDir(): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'train-transfer-station-index-'));
  dirs.push(dir);
  return dir;
}

function openSnapshots(dir: string): SqliteSnapshotStore {
  const store = new SqliteSnapshotStore(path.join(dir, 'snapshots.db'));
  stores.push(store);
  return store;
}

function openStationIndex(dir: string): SqliteStationDepartureStore {
  const store = new SqliteStationDepartureStore(path.join(dir, 'snapshots.db'));
  stores.push(store);
  return store;
}

function timetable(serviceDate: string, body: string): string {
  return [
    '离线数据版本：test',
    '开行日期：' + serviceDate.replace(/-/g, '/'),
    '共计2趟',
    '',
    body,
  ].join('\n');
}

afterEach(() => {
  while (stores.length > 0) stores.pop()?.close();
  while (dirs.length > 0) {
    const dir = dirs.pop();
    if (dir) fs.rmSync(dir, { recursive: true, force: true });
  }
});

describe('station_departure 索引', () => {
  it('按站与日期区间返回发车，保留停运标记并兼容“站”后缀', async () => {
    const dir = tempDir();
    const snapshots = openSnapshots(dir);
    await snapshots.write('2026-12-07', timetable('2026-12-07', [
      '@cancelled',
      'G1',
      '甲站\t08:00\t08:00',
      '丙站\t10:00\t10:00',
      '',
      'G2',
      '甲站\t09:00\t09:00',
      '乙站\t09:30\t09:30',
      '丙站\t11:00\t11:00',
    ].join('\n')));
    const raw = new Database(path.join(dir, 'snapshots.db'));
    raw.query(`
      INSERT OR REPLACE INTO station_identity (station_name, telecode, source, updated_at)
      VALUES ('甲', 'JIA', 'test', 1000)
    `).run();
    raw.close();

    const index = openStationIndex(dir);
    const jia = index.query('甲站', '2026-12-07', '2026-12-07');
    expect(jia.dates).toEqual(['2026-12-07']);
    expect(jia.rows.map((row) => row.trainCode)).toEqual(['G1', 'G2']);
    expect(jia.rows.map((row) => row.depMin)).toEqual([8 * 60, 9 * 60]);
    expect(jia.rows[0]).toMatchObject({
      stationName: '甲',
      stationCode: 'JIA',
      serviceDate: '2026-12-07',
      cancelled: true,
    });
    expect(jia.rows[1].cancelled).toBe(false);

    const yi = index.query('乙', '2026-12-07', '2026-12-07');
    expect(yi.rows.map((row) => row.trainCode)).toEqual(['G2']);
    expect(yi.rows[0].depMin).toBe(9 * 60 + 30);
  });

  it('跨多个服务日按日期与发车时间排序', async () => {
    const dir = tempDir();
    const snapshots = openSnapshots(dir);
    await snapshots.write('2026-12-07', timetable('2026-12-07', [
      'G1', '甲站\t08:00\t08:00', '丙站\t10:00\t10:00',
    ].join('\n')));
    await snapshots.write('2026-12-08', timetable('2026-12-08', [
      'G1', '甲站\t07:30\t07:30', '丙站\t09:30\t09:30',
    ].join('\n')));

    const rows = openStationIndex(dir).query('甲', '2026-12-07', '2026-12-08').rows;
    expect(rows.map((row) => [row.serviceDate, row.depMin])).toEqual([
      ['2026-12-07', 8 * 60],
      ['2026-12-08', 7 * 60 + 30],
    ]);
  });

  it('旧快照没有索引时在查询前回填，快照换版后重建', async () => {
    const dir = tempDir();
    const file = path.join(dir, 'snapshots.db');
    const snapshots = new SqliteSnapshotStore(file);
    stores.push(snapshots);
    await snapshots.write('2026-12-07', timetable('2026-12-07', [
      'G1', '甲站\t08:00\t08:00', '丙站\t10:00\t10:00',
    ].join('\n')));

    const raw = new Database(file);
    raw.query('DELETE FROM station_departure WHERE service_date = ?').run('2026-12-07');
    raw.query('UPDATE dated_snapshot SET station_index_revision = 0 WHERE service_date = ?')
      .run('2026-12-07');
    raw.close();

    const index = openStationIndex(dir);
    expect(index.query('甲', '2026-12-07', '2026-12-07').rows[0].depMin).toBe(8 * 60);

    await snapshots.write('2026-12-07', timetable('2026-12-07', [
      'G1', '甲站\t08:20\t08:20', '丙站\t10:20\t10:20',
    ].join('\n')));
    expect(index.query('甲', '2026-12-07', '2026-12-07').rows[0].depMin).toBe(8 * 60 + 20);
  });

  it('无快照或非法区间返回空结果', () => {
    const index = openStationIndex(tempDir());
    expect(index.query('甲', '2026-12-07', '2026-12-09')).toEqual({ rows: [], dates: [] });
    expect(index.query('甲', '2026-12-09', '2026-12-07')).toEqual({ rows: [], dates: [] });
  });
});
