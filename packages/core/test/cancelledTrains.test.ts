/** 路路通停运 tombstone：快照往返、离线排除、12306 复核与来源优先级。 */
import { afterEach, describe, expect, it } from 'bun:test';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import type { HttpRequest, HttpResponse } from '../src/bridge';
import { LuLuTongUpdater } from '../src/luLuTong';
import { SearchEngine } from '../src/searchEngine';
import { ServiceCalendar } from '../src/serviceCalendar';
import { SqliteServiceStatusStore } from '../src/server/serviceStatusStore';
import { SqliteSnapshotStore } from '../src/server/snapshotStore';
import { TimetableLoader } from '../src/timetable';
import {
  DESKTOP_PROFILE,
  RunStatus,
  SearchOptions,
  type TimetableRecord,
} from '../src/types';
import { NodeBridge } from './nodeBridge';

const dirs: string[] = [];
const stores: SqliteServiceStatusStore[] = [];

function tempDir(): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'train-transfer-cancelled-'));
  dirs.push(dir);
  return dir;
}

function timetableText(): string {
  return [
    '离线数据版本：test',
    '开行日期：2026/12/07',
    '共计2趟',
    '',
    '@cancelled',
    'G1',
    '甲站\t08:00\t08:00',
    '丙站\t10:00\t10:00',
    '',
    'G2',
    '甲站\t09:00\t09:00',
    '丙站\t11:00\t11:00',
    '',
  ].join('\n');
}

function makeDataDir(): string {
  const dir = tempDir();
  fs.writeFileSync(path.join(dir, '列车时刻表.txt'), timetableText(), 'utf8');
  return dir;
}

function datedTimetableText(serviceDate: string, cancelledG1: boolean): string {
  return [
    '离线数据版本：test',
    '开行日期：' + serviceDate.replace(/-/g, '/'),
    '共计2趟',
    '',
    ...(cancelledG1 ? ['@cancelled'] : []),
    'G1',
    '甲站\t08:00\t08:00',
    '丙站\t10:00\t10:00',
    '',
    'G2',
    '甲站\t09:00\t09:00',
    '丙站\t11:00\t11:00',
    '',
  ].join('\n');
}

class StatusBridge extends NodeBridge {
  calls = 0;
  mode: 'running' | 'stopped' | 'fail' = 'running';

  override async http(_request: HttpRequest): Promise<HttpResponse> {
    this.calls++;
    if (this.mode === 'fail') return { ok: false, status: 503, text: '' };
    return {
      ok: true,
      status: 200,
      text: '{"running_list":[{"date":"20261207","flag":"' +
        (this.mode === 'running' ? '1' : '0') + '"}]}',
    };
  }
}

function options(): SearchOptions {
  const opt = new SearchOptions();
  opt.maxTransfers = 0;
  opt.topK = 10;
  opt.anyTime = true;
  return opt;
}

function hasTrain(engineResult: Awaited<ReturnType<SearchEngine['search']>>, code: string): boolean {
  return engineResult.journeys.some((journey) =>
    journey.legs.some((leg) => leg.code === code));
}

afterEach(() => {
  ServiceCalendar.clearCache();
  while (stores.length > 0) stores.pop()?.close();
  while (dirs.length > 0) {
    const dir = dirs.pop();
    if (dir) fs.rmSync(dir, { recursive: true, force: true });
  }
});

describe('停运 tombstone', () => {
  it('@cancelled 写入快照后能被解析回 Train.cancelled', async () => {
    const records: TimetableRecord[] = [
      {
        trainIndex: 0,
        displayName: 'G1',
        typeChar: 'G',
        typeRank: 10,
        numberValue: 1,
        tail: '',
        stationLines: ['甲站\t08:00\t08:00', '丙站\t10:00\t10:00'],
        cancelled: true,
      },
      {
        trainIndex: 1,
        displayName: 'G2',
        typeChar: 'G',
        typeRank: 10,
        numberValue: 2,
        tail: '',
        stationLines: ['甲站\t09:00\t09:00', '丙站\t11:00\t11:00'],
      },
    ];
    const text = LuLuTongUpdater.buildTimetableText(new Date(2026, 11, 7), 'test', records);
    expect(text).toMatch(/@cancelled\r?\nG1/);

    const dir = tempDir();
    fs.writeFileSync(path.join(dir, '列车时刻表.txt'), text, 'utf8');
    const data = await TimetableLoader.loadAll(new NodeBridge(), dir, { platforms: false });
    const byCode = new Map(data.trains.map((train) => [train.code, train]));
    expect(byCode.get('G1')?.cancelled).toBe(true);
    expect(byCode.get('G2')?.cancelled).toBe(false);
  });

  it('离线查询直接排除路路通停运车', async () => {
    const engine = new SearchEngine();
    await engine.init(new NodeBridge(), makeDataDir(), { platforms: false });
    const out = await engine.search(
      '甲站', '丙站', options(), DESKTOP_PROFILE,
      { travelDate: new Date(2026, 11, 7), verifyOnline: false },
    );

    expect(hasTrain(out, 'G2')).toBe(true);
    expect(hasTrain(out, 'G1')).toBe(false);
  });

  it('同一车次号在不同服务日是不同屏蔽实例', async () => {
    const dir = makeDataDir();
    const dbPath = path.join(dir, 'snapshots.db');
    const writer = new SqliteSnapshotStore(dbPath);
    await writer.write('2026-12-07', datedTimetableText('2026-12-07', true));
    await writer.write('2026-12-08', datedTimetableText('2026-12-08', false));
    writer.close();

    const source = new SqliteSnapshotStore(dbPath);
    try {
      const engine = new SearchEngine();
      await engine.init(new NodeBridge(), dir, {
        platforms: false,
        snapshotSource: source,
      });
      const stopped = await engine.search(
        '甲站', '丙站', options(), DESKTOP_PROFILE,
        { travelDate: new Date(2026, 11, 7), verifyOnline: false },
      );
      const running = await engine.search(
        '甲站', '丙站', options(), DESKTOP_PROFILE,
        { travelDate: new Date(2026, 11, 8), verifyOnline: false },
      );

      expect(hasTrain(stopped, 'G1')).toBe(false);
      expect(hasTrain(stopped, 'G2')).toBe(true);
      expect(hasTrain(running, 'G1')).toBe(true);
      expect(hasTrain(running, 'G2')).toBe(true);

      for (const mode of ['multi', 'split'] as const) {
        const otherMode = await engine.search(
          '甲站', '丙站', options(), DESKTOP_PROFILE,
          { mode, travelDate: new Date(2026, 11, 8), verifyOnline: false },
        );
        expect(hasTrain(otherMode, 'G1'), mode + ' 不应被前一天停运误杀').toBe(true);
      }
    } finally {
      source.close();
    }
  });

  it('12306 明确 Running 时恢复路路通停运车，并覆盖低优先级状态', async () => {
    const dir = makeDataDir();
    const bridge = new StatusBridge();
    bridge.capabilities = { ...bridge.capabilities, canNetwork: true };
    const store = new SqliteServiceStatusStore(path.join(dir, 'snapshots.db'));
    stores.push(store);
    await store.write({
      trainCode: 'G1',
      serviceDate: '2026-12-07',
      status: RunStatus.Stopped,
      checkedAt: 1000,
      source: 'lulutong',
    });

    const engine = new SearchEngine();
    await engine.init(bridge, dir, { platforms: false, serviceStatusStore: store });
    const out = await engine.search(
      '甲站', '丙站', options(), DESKTOP_PROFILE,
      { travelDate: new Date(2026, 11, 7) },
    );

    expect(hasTrain(out, 'G1')).toBe(true);
    expect(hasTrain(out, 'G2')).toBe(true);
    expect(await store.read('G1', '2026-12-07')).toMatchObject({
      status: RunStatus.Running,
      source: '12306',
    });
  });

  it('12306 Unknown 不恢复停运车，也不覆盖路路通停运', async () => {
    const dir = makeDataDir();
    const bridge = new StatusBridge();
    bridge.mode = 'fail';
    bridge.capabilities = { ...bridge.capabilities, canNetwork: true };
    const store = new SqliteServiceStatusStore(path.join(dir, 'snapshots.db'));
    stores.push(store);
    await store.write({
      trainCode: 'G1',
      serviceDate: '2026-12-07',
      status: RunStatus.Stopped,
      checkedAt: 1000,
      source: 'lulutong',
    });

    const engine = new SearchEngine();
    await engine.init(bridge, dir, { platforms: false, serviceStatusStore: store });
    const out = await engine.search(
      '甲站', '丙站', options(), DESKTOP_PROFILE,
      { travelDate: new Date(2026, 11, 7) },
    );

    expect(hasTrain(out, 'G2')).toBe(true);
    expect(hasTrain(out, 'G1')).toBe(false);
    expect(await store.read('G1', '2026-12-07')).toMatchObject({
      status: RunStatus.Stopped,
      source: 'lulutong',
      checkedAt: 1000,
    });
  });
});
