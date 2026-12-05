/** 多换乘模式的同城接驳与到达窗剪枝：用合成时刻表锁定语义，避免依赖母版数据。 */
import { describe, expect, it } from 'bun:test';
import { MultiTransferSearch } from '../src/multiTransfer';
import { SearchModes } from '../src/searchModes';
import { TimetableData } from '../src/timetable';
import {
  DESKTOP_PROFILE, MultiOptions, SearchOptions, Station, Train, isCityLeg,
} from '../src/types';

function addStation(data: TimetableData, name: string): number {
  const s = new Station();
  s.id = data.stations.length;
  s.name = name;
  data.stations.push(s);
  data.index.set(name, s.id);
  return s.id;
}

function linkBoth(data: TimetableData, a: number, b: number, minutes: number): void {
  data.stations[a].links.push({ to: b, minutes, source: 'local' });
  data.stations[b].links.push({ to: a, minutes, source: 'local' });
}

function addTrain(
  data: TimetableData, code: string, stops: Array<[station: number, arr: number, dep: number]>,
): void {
  const t = new Train(code, 'G');
  t.stopStation = Int32Array.from(stops.map((s) => s[0]));
  t.arr = Int32Array.from(stops.map((s) => s[1]));
  t.dep = Int32Array.from(stops.map((s) => s[2]));
  data.trains.push(t);
}

function makeOptions(): MultiOptions {
  const opt = new MultiOptions();
  opt.maxTransfers = 1;
  opt.minTransfers = 0;
  opt.minTransferMinutes = 10;
  opt.maxTotalMinutes = 24 * 60;
  opt.topK = 10;
  opt.beamWidth = 200;
  opt.maxExpandedStates = 0;
  opt.departEarliest = 0;
  opt.departLatest = 1439;
  return opt;
}

describe('多换乘的同城接驳', () => {
  it('起点同城：开启后从同城站上车，关闭后不越界', () => {
    const data = new TimetableData();
    const jia = addStation(data, '甲');
    const jiaEast = addStation(data, '甲东');
    const bing = addStation(data, '丙');
    linkBoth(data, jia, jiaEast, 20);
    addTrain(data, 'G1', [[jiaEast, 600, 600], [bing, 720, 720]]);

    const on = makeOptions();
    on.includeSameCityAtStart = true;
    const hit = new MultiTransferSearch(data).search(jia, bing, on);
    expect(hit.journeys.length).toBe(1);
    const j = hit.journeys[0];
    expect(j.legs.map((l) => l.code)).toEqual(['G1']);
    expect(j.cityLegs.length).toBe(1);
    expect(j.cityLegs[0]).toMatchObject({ fromStation: jia, toStation: jiaEast, minutes: 20 });
    expect(j.sequence.length).toBe(2);
    expect(isCityLeg(j.sequence[0])).toBe(true);
    expect(j.firstDep).toBe(600);
    expect(j.arrival).toBe(720);

    const off = makeOptions();
    off.includeSameCityAtStart = false;
    const miss = new MultiTransferSearch(data).search(jia, bing, off);
    expect(miss.journeys.length).toBe(0);
  });

  it('中途同城：换乘预留叠加接驳时间，关闭后不走同城边', () => {
    const data = new TimetableData();
    const jia = addStation(data, '甲');
    const yi = addStation(data, '乙');
    const yiSouth = addStation(data, '乙南');
    const bing = addStation(data, '丙');
    linkBoth(data, yi, yiSouth, 30);
    addTrain(data, 'G101', [[jia, 480, 480], [yi, 600, 600]]);
    addTrain(data, 'G102', [[yiSouth, 700, 700], [bing, 800, 800]]);

    const on = makeOptions();
    on.minTransfers = 1;
    const hit = new MultiTransferSearch(data).search(jia, bing, on);
    expect(hit.journeys.length).toBe(1);
    const j = hit.journeys[0];
    expect(j.legs.map((l) => l.code)).toEqual(['G101', 'G102']);
    expect(j.cityLegs.length).toBe(1);
    expect(j.cityLegs[0]).toMatchObject({
      fromStation: yi, toStation: yiSouth, startAbs: 600, endAbs: 640, minutes: 30,
    });
    expect(j.legs[1].depAbs).toBe(700);

    const off = makeOptions();
    off.minTransfers = 1;
    off.allowSameCityTransfer = false;
    const miss = new MultiTransferSearch(data).search(jia, bing, off);
    expect(miss.journeys.length).toBe(0);
  });

  it('回头路剪枝：不把已访问的站再排进方案', () => {
    const data = new TimetableData();
    const jia = addStation(data, '甲');
    const yi = addStation(data, '乙');
    const bing = addStation(data, '丙');
    const ding = addStation(data, '丁');
    addTrain(data, 'A1', [[jia, 480, 480], [yi, 540, 540]]);
    addTrain(data, 'A2', [[yi, 560, 560], [jia, 620, 620]]);
    addTrain(data, 'A3', [[jia, 640, 640], [bing, 720, 720]]);
    addTrain(data, 'A4', [[bing, 740, 740], [ding, 800, 800]]);

    const opt = makeOptions();
    opt.maxTransfers = 3;
    opt.minTransfers = 0;
    const out = new MultiTransferSearch(data).search(jia, ding, opt);
    const codes = out.journeys.map((j) => j.legs.map((l) => l.code).join('/'));
    expect(codes).toContain('A3/A4');
    expect(codes.some((c) => c.split('/').includes('A2')), '不应出现甲→乙→甲的回头路').toBe(false);
    for (const j of out.journeys) expect(j.transferCount()).toBeLessThanOrEqual(1);
  });
});

describe('多换乘的到达窗剪枝', () => {
  it('到达钟点越上限的直接截断', () => {
    const data = new TimetableData();
    const jia = addStation(data, '甲');
    const bing = addStation(data, '丙');
    addTrain(data, 'G1', [[jia, 480, 480], [bing, 700, 700]]);

    const late = makeOptions();
    late.arriveEarliest = 0;
    late.arriveLatest = 600;
    expect(new MultiTransferSearch(data).search(jia, bing, late).journeys.length).toBe(0);

    const ok = makeOptions();
    ok.arriveEarliest = 0;
    ok.arriveLatest = 720;
    expect(new MultiTransferSearch(data).search(jia, bing, ok).journeys.length).toBe(1);
  });

  it('次日勾选：只保留次日且钟点在上限内的方案', () => {
    const data = new TimetableData();
    const jia = addStation(data, '甲');
    const bing = addStation(data, '丙');
    addTrain(data, 'G1', [[jia, 900, 900], [bing, 1500, 1500]]);

    const before = makeOptions();
    before.arriveEarliest = 0;
    before.arriveLatest = 120;
    before.arriveNextDay = true;
    const next = new MultiTransferSearch(data).search(jia, bing, before);
    expect(next.journeys.length).toBe(1);
    expect(next.journeys[0].arrival).toBe(1500);

    const tooLate = makeOptions();
    tooLate.arriveEarliest = 0;
    tooLate.arriveLatest = 30;
    tooLate.arriveNextDay = true;
    expect(new MultiTransferSearch(data).search(jia, bing, tooLate).journeys.length).toBe(0);
  });

  it('到达日上限按绝对日截断跨日方案', () => {
    const data = new TimetableData();
    const jia = addStation(data, '甲');
    const bing = addStation(data, '丙');
    addTrain(data, 'G1', [[jia, 900, 900], [bing, 1500, 1500]]);

    const zero = makeOptions();
    zero.maxArrivalDays = 0;
    expect(new MultiTransferSearch(data).search(jia, bing, zero).journeys.length).toBe(0);

    const one = makeOptions();
    one.maxArrivalDays = 1;
    expect(new MultiTransferSearch(data).search(jia, bing, one).journeys.length).toBe(1);
  });
});

describe('多换乘选项映射', () => {
  it('到达窗与同城开关从 SearchOptions 透传', () => {
    const so = new SearchOptions();
    so.arriveEarliest = 300;
    so.arriveLatest = 600;
    so.arriveNextDay = true;
    so.allowSameCityTransfer = false;
    so.includeSameCityAtStart = true;
    const mo = SearchModes.buildMultiOptions(so, DESKTOP_PROFILE, 0);
    expect(mo.arriveEarliest).toBe(300);
    expect(mo.arriveLatest).toBe(600);
    expect(mo.arriveNextDay).toBe(true);
    expect(mo.allowSameCityTransfer).toBe(false);
    expect(mo.includeSameCityAtStart).toBe(true);
  });
});
