/** 日期化窗口：SQLite 快照、跨午夜上车、日期唯一车次与窗口边界。 */
import { afterEach, describe, expect, it } from 'bun:test';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { Journey } from '../src/types';
import { TimetableLoader } from '../src/timetable';
import { SearchEngine } from '../src/searchEngine';
import {
  DESKTOP_PROFILE,
  SearchOptions,
  type Leg,
} from '../src/types';
import { SqliteSnapshotStore } from '../src/server/snapshotStore';
import { NodeBridge } from './nodeBridge';

const tempDirs: string[] = [];
const stores: SqliteSnapshotStore[] = [];

function makeDataDir(files: Record<string, string>): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'train-transfer-dated-'));
  tempDirs.push(dir);
  for (const name of Object.keys(files)) {
    fs.writeFileSync(path.join(dir, name), files[name], 'utf8');
  }
  return dir;
}

function timetable(serviceDate: string, body: string): string {
  const trainCount = body.split('\n')
    .filter((line) => /^[A-Za-z0-9]+$/.test(line.trim())).length;
  return [
    '离线数据版本：test-' + serviceDate,
    '开行日期：' + serviceDate.replace(/-/g, '/'),
    '共计' + trainCount + '趟',
    '',
    body,
  ].join('\n');
}

async function writeSnapshots(dir: string, snapshots: Record<string, string>): Promise<string> {
  const dbPath = path.join(dir, 'snapshots.db');
  const store = new SqliteSnapshotStore(dbPath);
  try {
    for (const serviceDate of Object.keys(snapshots)) {
      await store.write(serviceDate, snapshots[serviceDate]);
    }
  } finally {
    store.close();
  }
  return dbPath;
}

function openStore(dir: string): SqliteSnapshotStore {
  const store = new SqliteSnapshotStore(path.join(dir, 'snapshots.db'));
  stores.push(store);
  return store;
}

const MAIN = timetable('2026-12-03', [
  'G1',
  '甲站\t08:00\t08:00',
  '丙站\t10:00\t10:00',
  '',
  'G2',
  '乙站\t06:00\t06:00',
  '甲站\t07:00\t07:00',
].join('\n'));

const SNAPSHOT_1204 = timetable('2026-12-04', [
  'G1',
  '甲站\t07:00\t07:00',
  '丙站\t09:00\t09:00',
  '',
  'Z9',
  '甲站\t12:00\t12:00',
  '丙站\t14:00\t14:00',
].join('\n'));

const SNAPSHOT_1205 = timetable('2026-12-05', [
  'G1',
  '甲站\t07:30\t07:30',
  '丙站\t09:30\t09:30',
  '',
  'Z1',
  '甲站\t23:50\t23:50',
  '乙站\t00:10\t00:10',
  '丙站\t00:30\t00:30',
].join('\n'));

const NEXT_DAY_MAIN = timetable('2026-12-03', [
  'G2',
  '乙站\t06:00\t06:00',
  '丙站\t07:00\t07:00',
  '',
  'G8',
  '甲站\t08:00\t08:00',
  '乙站\t09:00\t09:00',
].join('\n'));

const NEXT_DAY_1205 = timetable('2026-12-05', [
  'G3',
  '甲站\t22:00\t22:00',
  '乙站\t23:30\t23:30',
].join('\n'));

const NEXT_DAY_1206 = timetable('2026-12-06', [
  'G7',
  '乙站\t00:10\t00:10',
  '丙站\t00:30\t00:30',
].join('\n'));

const OUTSIDE_WINDOW_1209 = timetable('2026-12-09', [
  'X9',
  '甲站\t08:00\t08:00',
  '丙站\t10:00\t10:00',
].join('\n'));

function makeOptions(): SearchOptions {
  const opt = new SearchOptions();
  opt.maxTransfers = 0;
  opt.topK = 10;
  opt.anyTime = true;
  return opt;
}

async function makeEngine(dir: string): Promise<SearchEngine> {
  const engine = new SearchEngine();
  await engine.init(new NodeBridge(), dir, {
    platforms: false,
    snapshotSource: openStore(dir),
  });
  return engine;
}

afterEach(() => {
  while (stores.length > 0) stores.pop()?.close();
  while (tempDirs.length > 0) {
    const dir = tempDirs.pop();
    if (dir) fs.rmSync(dir, { recursive: true, force: true });
  }
});

describe('日期化时刻表窗口', () => {
  it('同日车次号在不同服务日是两个实例，签名不会合并', async () => {
    const dir = makeDataDir({ '列车时刻表.txt': MAIN });
    await writeSnapshots(dir, {
      '2026-12-04': SNAPSHOT_1204,
      '2026-12-05': SNAPSHOT_1205,
    });
    const bridge = new NodeBridge();
    const base = await TimetableLoader.loadAll(bridge, dir, { platforms: false });
    const window = await TimetableLoader.loadWindow(bridge, dir, {
      travelDate: '2026-12-05',
      maxArrivalDays: 3,
      snapshotSource: openStore(dir),
      platforms: false,
      seed: base,
    });

    expect(window).not.toBeNull();
    const sameCode = window!.trains.filter((train) => train.code === 'G1');
    expect(sameCode.map((train) => train.serviceDate).sort()).toEqual(['2026-12-04', '2026-12-05']);

    const makeJourney = (trainIndex: number): Journey => {
      const train = window!.trains[trainIndex];
      const leg: Leg = {
        trainId: trainIndex,
        code: train.code,
        fromStation: train.stopStation[0],
        toStation: train.stopStation[1],
        depAbs: train.dep[0],
        arrAbs: train.arr[1],
        serviceDate: train.serviceDate,
      };
      const journey = new Journey();
      journey.legs = [leg];
      journey.sequence = [leg];
      journey.firstDep = leg.depAbs;
      journey.arrival = leg.arrAbs;
      return journey;
    };

    const first = window!.trains.indexOf(sameCode[0]);
    const second = window!.trains.indexOf(sameCode[1]);
    expect(makeJourney(first).signature()).not.toBe(makeJourney(second).signature());
  });

  it('查询日 12-05 不含只在 12-04 开行的车', async () => {
    const dir = makeDataDir({ '列车时刻表.txt': MAIN });
    await writeSnapshots(dir, {
      '2026-12-04': SNAPSHOT_1204,
      '2026-12-05': SNAPSHOT_1205,
    });
    const engine = await makeEngine(dir);
    const out = await engine.search(
      '甲站', '丙站', makeOptions(), DESKTOP_PROFILE,
      { travelDate: new Date(2026, 11, 5), verifyOnline: false },
    );

    expect(out.journeys.length).toBeGreaterThan(0);
    expect(out.journeys.every((journey) => journey.legs.every((leg) => leg.code !== 'Z9'))).toBe(true);
    expect(out.journeys.every((journey) => journey.legs.every((leg) => leg.serviceDate === '2026-12-05'))).toBe(true);
  });

  it('12-06 查 12-05 深夜始发车：00:10 上车归到 12-05 服务日', async () => {
    const dir = makeDataDir({ '列车时刻表.txt': MAIN });
    await writeSnapshots(dir, {
      '2026-12-04': SNAPSHOT_1204,
      '2026-12-05': SNAPSHOT_1205,
    });
    const engine = await makeEngine(dir);
    const out = await engine.search(
      '乙站', '丙站', makeOptions(), DESKTOP_PROFILE,
      { travelDate: new Date(2026, 11, 6), verifyOnline: false },
    );

    expect(out.journeys.length).toBe(1);
    const leg = out.journeys[0].legs[0];
    expect(leg.code).toBe('Z1');
    expect(leg.serviceDate).toBe('2026-12-05');
    expect(leg.depAbs).toBe(10);
    expect(leg.arrAbs).toBe(30);
  });

  it('查询 12-05 不返回 12-06 凌晨才上车的同一趟车', async () => {
    const dir = makeDataDir({ '列车时刻表.txt': MAIN });
    await writeSnapshots(dir, {
      '2026-12-04': SNAPSHOT_1204,
      '2026-12-05': SNAPSHOT_1205,
    });
    const engine = await makeEngine(dir);
    const out = await engine.search(
      '乙站', '丙站', makeOptions(), DESKTOP_PROFILE,
      { travelDate: new Date(2026, 11, 5), verifyOnline: false },
    );

    expect(out.journeys.length).toBe(0);
  });

  it('未来服务日快照只能用于换乘，不能作为首段上车', async () => {
    const dir = makeDataDir({ '列车时刻表.txt': NEXT_DAY_MAIN });
    await writeSnapshots(dir, {
      '2026-12-05': NEXT_DAY_1205,
      '2026-12-06': NEXT_DAY_1206,
    });
    const engine = await makeEngine(dir);

    const direct = await engine.search(
      '乙站', '丙站', makeOptions(), DESKTOP_PROFILE,
      { travelDate: new Date(2026, 11, 5), verifyOnline: false },
    );
    expect(direct.journeys.length).toBe(0);

    const opt = makeOptions();
    opt.maxTransfers = 1;
    opt.minTransferMinutes = 10;
    const transfer = await engine.search(
      '甲站', '丙站', opt, DESKTOP_PROFILE,
      { travelDate: new Date(2026, 11, 5), verifyOnline: false },
    );

    expect(transfer.journeys.length).toBe(1);
    expect(transfer.journeys[0].legs.map((leg) => leg.code)).toEqual(['G3', 'G7']);
    expect(transfer.journeys[0].legs.map((leg) => leg.serviceDate))
      .toEqual(['2026-12-05', '2026-12-06']);
    expect(transfer.journeys[0].firstDep).toBe(22 * 60);
    expect(transfer.journeys[0].arrival).toBe(24 * 60 + 30);
  });

  it('窗口外的快照不会进入时刻表', async () => {
    const dir = makeDataDir({ '列车时刻表.txt': MAIN });
    await writeSnapshots(dir, {
      '2026-12-05': SNAPSHOT_1205,
      '2026-12-09': OUTSIDE_WINDOW_1209,
    });
    const window = await TimetableLoader.loadWindow(new NodeBridge(), dir, {
      travelDate: '2026-12-05',
      maxArrivalDays: 3,
      snapshotSource: openStore(dir),
      platforms: false,
    });

    expect(window).not.toBeNull();
    expect(window!.trains.some((train) => train.code === 'X9')).toBe(false);
    expect(window!.snapshotDates).toEqual(['2026-12-05']);
  });

  it('只有邻日快照时按服务日平移，并提示缺少当天快照', async () => {
    const dir = makeDataDir({ '列车时刻表.txt': MAIN });
    await writeSnapshots(dir, { '2026-12-04': SNAPSHOT_1204 });
    const engine = await makeEngine(dir);
    const out = await engine.search(
      '甲站', '丙站', makeOptions(), DESKTOP_PROFILE,
      { travelDate: new Date(2026, 11, 5), verifyOnline: false },
    );

    expect(out.dataAsOf).toBe('2026-12-04');
    expect(out.staleNotice).toContain('2026-12-05');
    expect(out.staleNotice).toContain('2026-12-04');
  });

  it('没有窗口快照时回退主表', async () => {
    const dir = makeDataDir({ '列车时刻表.txt': MAIN });
    await writeSnapshots(dir, {});
    const engine = await makeEngine(dir);
    const out = await engine.search(
      '甲站', '丙站', makeOptions(), DESKTOP_PROFILE,
      { travelDate: new Date(2026, 11, 5), verifyOnline: false },
    );

    expect(out.journeys.length).toBeGreaterThan(0);
    expect(out.dataAsOf).toBe('2026-12-03');
    expect(out.staleNotice).toContain('2026-12-05');
    expect(out.staleNotice).toContain('2026-12-03');
  });

  it('只有数据库快照、主表为空时用最近快照建立基础数据并可搜索', async () => {
    const dir = makeDataDir({ '列车时刻表.txt': timetable('2026-11-26', '') });
    await writeSnapshots(dir, {
      '2026-12-04': SNAPSHOT_1204,
      '2026-12-05': SNAPSHOT_1205,
    });
    const engine = await makeEngine(dir);

    expect(engine.getData().trains.length).toBeGreaterThan(0);
    const out = await engine.search(
      '甲站', '丙站', makeOptions(), DESKTOP_PROFILE,
      { travelDate: new Date(2026, 11, 5), verifyOnline: false },
    );

    expect(out.journeys.length).toBeGreaterThan(0);
    expect(out.journeys.every((journey) =>
      journey.legs.every((leg) => leg.serviceDate === '2026-12-05'))).toBe(true);
    expect(out.dataAsOf).toBe('2026-12-05');
  });
});
