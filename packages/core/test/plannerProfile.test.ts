/** 性能档位的标签上限：构造多趟并行标签，验证上限按查询生效且不改变基本结果。 */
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

/**
 * 甲 → 乙 14 趟并行高铁，用来堆出可截断的标签束。
 * 乙同时作为目的地：中间视图按 maxLabels 截断，终点候选不截断。
 */
function makeData(): { data: TimetableData; from: number; middle: number } {
  const data = new TimetableData();
  const from = addStation(data, '甲');
  const middle = addStation(data, '乙');
  for (let i = 0; i < 14; i++) {
    const dep = 360 + i * 10;
    addTrain(data, 'G' + (100 + i), [[from, dep, dep], [middle, dep + 120, dep + 120]]);
  }
  return { data, from, middle };
}

function makeOptions(): SearchOptions {
  const opt = new SearchOptions();
  opt.maxTransfers = 1;
  opt.minTransferMinutes = 5;
  opt.departEarliest = 0;
  opt.departLatest = 1439;
  opt.topK = 50;
  opt.anyTime = true;
  return opt;
}

function labelCount(planner: Planner, station: number): number {
  const text = planner.describeLabels(station).trim();
  return text === '' ? 0 : text.split('\n').length;
}

describe('性能档位的标签上限', () => {
  it('构造参数控制中间站标签数，终点候选不受上限截断', () => {
    const { data, from, middle } = makeData();
    const opt = makeOptions();

    const limited = new Planner(data, { maxLabels: 3 });
    const limitedResult = limited.search(from, middle, opt);
    expect(labelCount(limited, middle)).toBe(3);
    expect(limitedResult.journeys.length).toBe(14);

    const standard = new Planner(data);
    const standardResult = standard.search(from, middle, opt);
    expect(labelCount(standard, middle)).toBe(12);
    expect(standardResult.journeys.length).toBe(14);
  });

  it('单次查询携带标签上限，并把非法值夹到至少 1', () => {
    const { data, from, middle } = makeData();
    const opt = makeOptions();
    const planner = new Planner(data, { maxLabels: 12 });

    const four = planner.search(from, middle, opt, { maxLabels: 4 });
    expect(labelCount(planner, middle)).toBe(4);
    expect(four.journeys.length).toBe(14);

    const one = planner.search(from, middle, opt, { maxLabels: 0 });
    expect(labelCount(planner, middle)).toBe(1);
    expect(one.journeys.length).toBe(14);
  });

  it('同一 Planner 的不同档位查询各自缓存，不互相覆盖', () => {
    const { data, from, middle } = makeData();
    const opt = makeOptions();
    const planner = new Planner(data);

    const four = planner.search(from, middle, opt, { maxLabels: 4 });
    const twelve = planner.search(from, middle, opt, { maxLabels: 12 });
    const fourAgain = planner.search(from, middle, opt, { maxLabels: 4 });

    expect(four.journeys.length).toBe(14);
    expect(twelve.journeys.length).toBe(14);
    expect(fourAgain.journeys.length).toBe(14);
    expect(fourAgain.journeys.map((journey) => journey.signature()))
      .toEqual(four.journeys.map((journey) => journey.signature()));
    expect(planner.cacheStats()).toMatchObject({ size: 2, misses: 2, hits: 1 });
  });
});
