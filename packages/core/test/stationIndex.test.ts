/** 站级发车索引：结构自洽，且普通模式在索引与全表扫描下结果逐条一致。 */
import { describe, expect, it } from 'bun:test';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { NodeBridge } from './nodeBridge';
import { TimetableData, TimetableLoader } from '../src/timetable';
import { Planner } from '../src/planner';
import { SearchOptions } from '../src/types';
import { buildStationDepartures, stationDeparturesOf } from '../src/stationIndex';

const here = path.dirname(fileURLToPath(import.meta.url));
const dataDir = path.resolve(here, '../../../data/base');

let cached: Promise<TimetableData> | null = null;
function load(): Promise<TimetableData> {
  if (cached === null) {
    cached = TimetableLoader.loadAll(new NodeBridge(), dataDir, { platforms: false });
  }
  return cached;
}

function makeOpt(maxTransfers: number): SearchOptions {
  const opt = new SearchOptions();
  opt.maxTransfers = maxTransfers;
  opt.minTransferMinutes = 8;
  opt.topK = 20;
  opt.departEarliest = 0;
  opt.departLatest = 1439;
  opt.anyTime = true;
  return opt;
}

function signatures(
  data: TimetableData, planner: Planner, from: string, to: string, opt: SearchOptions,
): { main: string[]; stats: string } {
  const fromId = data.findStation(from);
  const toId = data.findStation(to);
  expect(fromId, '起点应存在：' + from).toBeGreaterThanOrEqual(0);
  expect(toId, '终点应存在：' + to).toBeGreaterThanOrEqual(0);
  const result = planner.search(fromId, toId, opt);
  return {
    main: result.journeys.map((j) => j.signature()),
    stats: result.stats,
  };
}

describe('站级发车索引', () => {
  it('按站覆盖全部停站，条目与车次停站一致且按发车时间升序', async () => {
    const data = await load();
    const index = stationDeparturesOf(data);
    expect(stationDeparturesOf(data), '同一份数据应复用同一索引').toBe(index);

    let expected = 0;
    for (let ti = 0; ti < data.trains.length; ti++) expected += data.trains[ti].stopCount();

    let total = 0;
    for (let sid = 0; sid < data.stations.length; sid++) {
      const trains = index.train[sid];
      if (!trains) continue;
      const stops = index.stop[sid];
      const times = index.time[sid];
      expect(stops.length).toBe(trains.length);
      expect(times.length).toBe(trains.length);
      for (let k = 1; k < times.length; k++) {
        if (times[k] < times[k - 1]) {
          throw new Error('站 ' + sid + ' 的发车时间未升序：' + k);
        }
      }
      const step = Math.max(1, times.length >> 3);
      for (let k = 0; k < times.length; k += step) {
        const t = data.trains[trains[k]];
        expect(t.stopStation[stops[k]], '索引指向的停站应属于该站').toBe(sid);
        expect(t.dep[stops[k]], '索引时间应等于该停站发车时间').toBe(times[k]);
      }
      total += times.length;
    }
    expect(total, '索引应覆盖时刻表的全部停站').toBe(expected);
  }, 180000);

  it('普通模式：索引拉取与全表扫描的方案签名、顺序、统计一致', async () => {
    const data = await load();
    const indexed = new Planner(data);
    const fullScan = new Planner(data, { stationIndex: false });
    const queries: Array<{ from: string; to: string; opt: SearchOptions }> = [
      { from: '北京南', to: '上海虹桥', opt: makeOpt(3) },
      { from: '北京南', to: '上海虹桥', opt: makeOpt(2) },
      { from: '广州南', to: '哈尔滨西', opt: makeOpt(3) },
      { from: '成都东', to: '西安北', opt: makeOpt(1) },
      { from: '徐州东', to: '南京南', opt: makeOpt(0) },
    ];
    for (const q of queries) {
      const a = signatures(data, indexed, q.from, q.to, q.opt);
      const b = signatures(data, fullScan, q.from, q.to, q.opt);
      const name = q.from + '→' + q.to + '，最多 ' + q.opt.maxTransfers + ' 次';
      expect(b.main, name + '：主结果').toEqual(a.main);
      expect(b.stats, name + '：统计').toBe(a.stats);
    }
  }, 300000);

  it('buildStationDepartures 不复用缓存，便于独立校验', async () => {
    const data = await load();
    const fresh = buildStationDepartures(data);
    const shared = stationDeparturesOf(data);
    expect(fresh).not.toBe(shared);
    let a = 0;
    let b = 0;
    for (let sid = 0; sid < data.stations.length; sid++) {
      if (fresh.time[sid]) a += fresh.time[sid].length;
      if (shared.time[sid]) b += shared.time[sid].length;
    }
    expect(a).toBe(b);
  }, 180000);
});
