/** 搜索债权回归：终点候选不截断，支配判断遵守出发/到达时间窗。 */
import { describe, expect, it } from 'bun:test';
import { Planner } from '../src/planner';
import { TimetableData } from '../src/timetable';
import { SearchOptions, Station, Train } from '../src/types';

function addStation(data: TimetableData, name: string): number {
  const s = new Station();
  s.id = data.stations.length;
  s.name = name;
  data.stations.push(s);
  data.index.set(name, s.id);
  return s.id;
}

function addTrain(
  data: TimetableData, code: string, stops: Array<[station: number, arr: number, dep: number]>,
): void {
  const t = new Train(code, 'G');
  t.stopStation = Int32Array.from(stops.map((s) => s[0]));
  t.arr = Int32Array.from(stops.map((s) => s[1]));
  t.dep = Int32Array.from(stops.map((s) => s[2]));
  t.groupId = data.trains.length + 1;
  data.trains.push(t);
}

function makeOptions(): SearchOptions {
  const opt = new SearchOptions();
  opt.maxTransfers = 0;
  opt.minTransferMinutes = 5;
  opt.departEarliest = 0;
  opt.departLatest = 1439;
  opt.topK = 50;
  opt.anyTime = true;
  return opt;
}

describe('搜索债权回归', () => {
  it('10.9 终点候选不受中间站标签上限截断', () => {
    const data = new TimetableData();
    const from = addStation(data, '甲');
    const to = addStation(data, '乙');
    for (let i = 0; i < 14; i++) {
      const dep = 360 + i * 10;
      addTrain(data, 'G' + (100 + i), [[from, dep, dep], [to, dep + 120, dep + 120]]);
    }

    const planner = new Planner(data, { maxLabels: 3 });
    const result = planner.search(from, to, makeOptions());
    expect(result.journeys.length).toBe(14);
    expect(new Set(result.journeys.map((j) => j.legs[0].code)).size).toBe(14);
  });

  it('10.10 不满足到达窗的标签不能淘汰合法终点候选', () => {
    const data = new TimetableData();
    const from = addStation(data, '北京南');
    const to = addStation(data, '上海虹桥');
    addTrain(data, 'G3', [[from, 1350, 1350], [to, 1430, 1430]]);
    addTrain(data, 'G6', [[from, 1200, 1200], [to, 1500, 1500]]);

    const opt = makeOptions();
    opt.departEarliest = 20 * 60;
    opt.arriveLatest = 2 * 60;
    opt.arriveNextDay = true;

    const planner = new Planner(data, { maxLabels: 12 });
    const result = planner.search(from, to, opt);
    expect(result.journeys.length).toBe(1);
    expect(result.journeys[0].legs[0].code).toBe('G6');
    expect(result.journeys[0].arrivalDayOffset()).toBe(1);
  });
});
