/** 稳定身份：站码导入、车次 train_no、快照版本与状态一致性。 */
import { afterEach, describe, expect, it } from 'bun:test';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { parseStationNameIndex } from '../src/stationCodes';
import { SqliteIdentityStore } from '../src/server/identityStore';
import { SqliteServiceStatusStore } from '../src/server/serviceStatusStore';
import { SqliteSnapshotStore } from '../src/server/snapshotStore';
import { RunStatus } from '../src/types';

const dirs: string[] = [];
const closers: Array<{ close(): void }> = [];

function tempDir(): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'train-transfer-identity-'));
  dirs.push(dir);
  return dir;
}

function track<T extends { close(): void }>(item: T): T {
  closers.push(item);
  return item;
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
  while (closers.length > 0) closers.pop()?.close();
  while (dirs.length > 0) fs.rmSync(dirs.pop() as string, { recursive: true, force: true });
});

describe('station_name.js 解析', () => {
  it('只接受三位大写电报码，站名去掉空格和方括号', () => {
    const map = parseStationNameIndex(
      '@beijing|北京[站]|BJP|1|0@shanghai|上海|SHH|2|0@bad|坏站|12|3',
    );
    expect(map.get('北京站')).toBe('BJP');
    expect(map.get('上海')).toBe('SHH');
    expect(map.size).toBe(2);
  });
});

describe('SqliteIdentityStore', () => {
  it('站码导入可重复执行，更新而不是重复插入', async () => {
    const store = track(new SqliteIdentityStore(path.join(tempDir(), 'snapshots.db')));
    const first = await store.importStations(
      new Map([['北京南', 'VNP'], ['上海虹桥', 'AOH']]),
      'lulutong',
      1000,
    );
    expect(first).toBe(2);
    expect((await store.readStation('北京南'))?.telecode).toBe('VNP');
    expect(store.stationCount()).toBe(2);

    await store.importStations(new Map([['北京南', 'BJP']]), 'manual', 2000);
    expect((await store.readStation('北京南'))?.telecode).toBe('BJP');
    expect((await store.readStation('北京南'))?.source).toBe('manual');
    expect(store.stationCount()).toBe(2);
  });

  it('车次身份绑定快照 revision，正文变化后旧身份失效', async () => {
    const dir = tempDir();
    const snapshot = track(new SqliteSnapshotStore(path.join(dir, 'snapshots.db')));
    const store = track(new SqliteIdentityStore(path.join(dir, 'snapshots.db')));
    await snapshot.write('2026-12-07', timetable('G1'));
    expect(await store.writeTrains([{
      trainCode: 'G1',
      serviceDate: '2026-12-07',
      trainNo: '24000000G10L',
      checkedAt: 1000,
      source: '12306',
    }])).toBe(1);
    expect((await store.readTrain('G1', '2026-12-07'))?.trainNo).toBe('24000000G10L');
    expect(store.trainCount('2026-12-07')).toBe(1);

    await snapshot.write('2026-12-07', timetable('G2'));
    expect(await store.readTrain('G1', '2026-12-07')).toBeNull();
    expect(store.trainCount('2026-12-07')).toBe(0);
  });

  it('身份变化后同一快照下的旧状态失效', async () => {
    const dir = tempDir();
    const snapshot = track(new SqliteSnapshotStore(path.join(dir, 'snapshots.db')));
    const identity = track(new SqliteIdentityStore(path.join(dir, 'snapshots.db')));
    const status = track(new SqliteServiceStatusStore(path.join(dir, 'snapshots.db')));
    await snapshot.write('2026-12-07', timetable('G1'));
    await identity.writeTrains([{
      trainCode: 'G1',
      serviceDate: '2026-12-07',
      trainNo: '24000000G10L',
      checkedAt: 1000,
      source: '12306',
    }]);
    await status.write({
      trainCode: 'G1',
      serviceDate: '2026-12-07',
      status: RunStatus.Running,
      checkedAt: 2000,
      source: '12306',
    });
    expect((await status.read('G1', '2026-12-07'))?.trainNo).toBe('24000000G10L');
    expect(status.coverage('2026-12-07')).toMatchObject({
      total: 1,
      running: 1,
    });

    await identity.writeTrains([{
      trainCode: 'G1',
      serviceDate: '2026-12-07',
      trainNo: '5l00000G1010',
      checkedAt: 3000,
      source: '12306',
    }]);
    expect(await status.read('G1', '2026-12-07')).toBeNull();
    expect(status.coverage('2026-12-07').total).toBe(0);
  });

  it('身份晚于状态落库时会回填空的 train_no', async () => {
    const dir = tempDir();
    const snapshot = track(new SqliteSnapshotStore(path.join(dir, 'snapshots.db')));
    const identity = track(new SqliteIdentityStore(path.join(dir, 'snapshots.db')));
    const status = track(new SqliteServiceStatusStore(path.join(dir, 'snapshots.db')));
    await snapshot.write('2026-12-07', timetable('G1'));
    await status.write({
      trainCode: 'G1',
      serviceDate: '2026-12-07',
      status: RunStatus.Running,
      checkedAt: 2000,
      source: '12306',
    });
    expect((await status.read('G1', '2026-12-07'))?.trainNo).toBe('');

    await identity.writeTrains([{
      trainCode: 'G1',
      serviceDate: '2026-12-07',
      trainNo: '24000000G10L',
      checkedAt: 3000,
      source: '12306',
    }]);
    expect((await status.read('G1', '2026-12-07'))?.trainNo).toBe('24000000G10L');
    expect(identity.linkStatuses('2026-12-07')).toBe(0);
  });

  it('身份晚到后回写快照正文，而不是只留在身份表', async () => {
    const dir = tempDir();
    const snapshot = track(new SqliteSnapshotStore(path.join(dir, 'snapshots.db')));
    const identity = track(new SqliteIdentityStore(path.join(dir, 'snapshots.db')));
    await snapshot.write('2026-12-07', timetable('G1'));
    await identity.importStations(new Map([['甲站', 'JIA'], ['乙站', 'YIZ']]), 'lulutong', 1000);
    await identity.writeTrains([{
      trainCode: 'G1',
      serviceDate: '2026-12-07',
      trainNo: '24000000G10L',
      checkedAt: 2000,
      source: '12306',
    }]);
    const body = snapshot.read('2026-12-07')?.text || '';
    expect(body).toContain('@train_no 24000000G10L\nG1');
    expect(body).toContain('甲站\t08:00\t08:00\tJIA');
    expect(body).toContain('乙站\t10:00\t10:00\tYIZ');
  });

  it('批量读取只返回当前版本的身份，删除服务日会清掉车次身份', async () => {
    const dir = tempDir();
    const snapshot = track(new SqliteSnapshotStore(path.join(dir, 'snapshots.db')));
    const store = track(new SqliteIdentityStore(path.join(dir, 'snapshots.db')));
    await snapshot.write('2026-12-07', timetable('G1'));
    await store.writeTrains([
      {
        trainCode: 'G1', serviceDate: '2026-12-07', trainNo: '24000000G10L',
        checkedAt: 1000, source: '12306',
      },
      {
        trainCode: 'G2', serviceDate: '2026-12-07', trainNo: '24000000G20K',
        checkedAt: 1000, source: '12306',
      },
    ]);
    const rows = await store.readManyTrains(['G1', 'G2', 'G3'], '2026-12-07');
    expect(Array.from(rows.keys())).toEqual(['G1', 'G2']);
    expect(store.removeTrains(['2026-12-07'])).toBe(2);
    expect(store.trainCount('2026-12-07')).toBe(0);
  });
});
