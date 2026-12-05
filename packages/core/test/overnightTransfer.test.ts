/** 多换乘隔夜衔接：放开等待上限，并保证长线枢纽不会被评分束挤掉。 */
import { describe, expect, it } from 'bun:test';
import { MultiTransferSearch } from '../src/multiTransfer';
import { SearchModes } from '../src/searchModes';
import { createSearchRequest } from '../src/searchRequest';
import { TimetableData } from '../src/timetable';
import {
  DESKTOP_PROFILE, MultiOptions, SearchOptions, Station, Train,
} from '../src/types';

function addStation(
  data: TimetableData,
  name: string,
  lat: number = 0,
  lon: number = 0,
): number {
  const station = new Station();
  station.id = data.stations.length;
  station.name = name;
  station.hasCoord = true;
  station.lat = lat;
  station.lon = lon;
  data.stations.push(station);
  data.index.set(name, station.id);
  return station.id;
}

function addTrain(
  data: TimetableData,
  code: string,
  stops: Array<[station: number, arr: number, dep: number]>,
): void {
  const train = new Train(code, 'G');
  train.stopStation = Int32Array.from(stops.map((stop) => stop[0]));
  train.arr = Int32Array.from(stops.map((stop) => stop[1]));
  train.dep = Int32Array.from(stops.map((stop) => stop[2]));
  data.trains.push(train);
}

function overnightOptions(): MultiOptions {
  const opt = new MultiOptions();
  opt.maxTransfers = 1;
  opt.minTransfers = 1;
  opt.minTransferMinutes = 10;
  opt.maxTotalMinutes = 48 * 60;
  opt.maxWaitMinutes = 12 * 60;
  opt.allowOvernightTransfer = true;
  opt.topK = 10;
  opt.beamWidth = 200;
  opt.maxExpandedStates = 0;
  opt.departEarliest = 0;
  opt.departLatest = 1439;
  return opt;
}

describe('多换乘隔夜衔接', () => {
  it('默认等待 4 小时接不上，开启后可以等到次日', () => {
    const data = new TimetableData();
    const jia = addStation(data, '甲');
    const yi = addStation(data, '乙');
    const bing = addStation(data, '丙');
    addTrain(data, 'G1', [[jia, 1200, 1200], [yi, 1320, 1320]]);
    // 次日 06:00；与上一段相隔 8 小时。
    addTrain(data, 'G2', [[yi, 1800, 1800], [bing, 1920, 1920]]);

    const closed = overnightOptions();
    closed.maxTotalMinutes = 24 * 60;
    closed.maxWaitMinutes = 240;
    closed.allowOvernightTransfer = false;
    expect(new MultiTransferSearch(data).search(jia, bing, closed).journeys.length).toBe(0);

    const open = new MultiTransferSearch(data).search(jia, bing, overnightOptions());
    expect(open.journeys.length).toBe(1);
    expect(open.journeys[0].legs.map((leg) => leg.code)).toEqual(['G1', 'G2']);
    expect(open.journeys[0].legs[1].depAbs).toBe(1800);
  });

  it('长线枢纽即使评分落后也会保留，避免整条路线被束剪掉', () => {
    const data = new TimetableData();
    const jia = addStation(data, '甲', 10, 0);
    const hub = addStation(data, '乙', 0.01, 0);
    const dest = addStation(data, '丙', 0, 0);
    addTrain(data, 'G1', [[jia, 1200, 1200], [hub, 1300, 1300]]);
    addTrain(data, 'G2', [[hub, 1800, 1800], [dest, 1900, 1900]]);

    // 四个离终点更近、时间更早的支线，把评分束的前几名占满。
    for (let i = 0; i < 4; i++) {
      const side = addStation(data, '丁' + i, 0.02, 0);
      addTrain(data, 'D' + i, [[jia, 600, 600], [side, 700, 700]]);
    }

    const opt = overnightOptions();
    opt.beamWidth = 3;
    expect(new MultiTransferSearch(data).search(jia, dest, opt).journeys.length).toBe(1);

    // 关掉隔夜开关时同时关闭“近距离保留”，证明结果差异来自保留策略。
    const plain = overnightOptions();
    plain.beamWidth = 3;
    plain.allowOvernightTransfer = false;
    expect(new MultiTransferSearch(data).search(jia, dest, plain).journeys.length).toBe(0);
  });

  it('选项映射与请求默认值', () => {
    const base = new SearchOptions();
    const closed = SearchModes.buildMultiOptions(base, DESKTOP_PROFILE);
    expect(closed.allowOvernightTransfer).toBe(false);
    expect(closed.maxWaitMinutes).toBe(240);
    expect(closed.maxTotalMinutes).toBe(24 * 60);

    base.allowOvernightTransfer = true;
    const open = SearchModes.buildMultiOptions(base, DESKTOP_PROFILE);
    expect(open.allowOvernightTransfer).toBe(true);
    expect(open.maxWaitMinutes).toBe(12 * 60);
    expect(open.maxTotalMinutes).toBe(48 * 60);

    expect(createSearchRequest().allowOvernightTransfer).toBe(false);
    expect(createSearchRequest({ allowOvernightTransfer: true }).allowOvernightTransfer)
      .toBe(true);
  });
});
