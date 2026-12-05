/** 规划缓存：同条件复用候选池，改条数仍命中，参数变化与结果篡改互不影响。 */
import { describe, expect, it } from 'bun:test';
import { Planner } from '../src/planner';
import type { PlanProfile } from '../src/planner';
import type { PlannerResultCache } from '../src/plannerCache';
import type { PlannerFrontierCache } from '../src/plannerFrontier';
import { TimetableData } from '../src/timetable';
import { SearchOptions, Station, Train } from '../src/types';

function addStation(data: TimetableData, name: string): number {
  const station = new Station();
  station.id = data.stations.length;
  station.name = name;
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
  train.groupId = data.trains.length + 1;
  data.trains.push(train);
}

function makeData(): { data: TimetableData; from: number; middle: number; to: number } {
  const data = new TimetableData();
  const from = addStation(data, '甲');
  const middle = addStation(data, '乙');
  const to = addStation(data, '丙');
  addTrain(data, 'G1', [[from, 480, 480], [middle, 540, 540]]);
  addTrain(data, 'G2', [[from, 600, 600], [to, 720, 720]]);
  addTrain(data, 'G3', [[middle, 560, 560], [to, 660, 660]]);
  return { data, from, middle, to };
}

function baseOptions(): SearchOptions {
  const opt = new SearchOptions();
  opt.maxTransfers = 1;
  opt.minTransferMinutes = 5;
  opt.departEarliest = 0;
  opt.departLatest = 1439;
  opt.anyTime = true;
  opt.topK = 10;
  return opt;
}

function signatures(
  planner: Planner,
  from: number,
  to: number,
  opt: SearchOptions,
  profile?: PlanProfile,
): string[] {
  return planner.search(from, to, opt, profile).journeys.map((journey) => journey.signature());
}

function freshSignatures(
  data: TimetableData,
  from: number,
  to: number,
  opt: SearchOptions,
  maxLabels?: number,
): string[] {
  return signatures(new Planner(data, { maxLabels }), from, to, opt);
}

class MemoryPlannerCache implements PlannerResultCache {
  readonly values = new Map<string, string>();
  gets = 0;
  sets = 0;
  deletes = 0;

  get(dataKey: string, key: string): string | null {
    this.gets++;
    return this.values.get(dataKey + '\u0001' + key) ?? null;
  }

  set(dataKey: string, key: string, value: string): void {
    this.sets++;
    this.values.set(dataKey + '\u0001' + key, value);
  }

  delete(dataKey: string, key: string): void {
    this.deletes++;
    this.values.delete(dataKey + '\u0001' + key);
  }
}

class MemoryFrontierCache implements PlannerFrontierCache {
  readonly values = new Map<string, string>();
  gets = 0;
  sets = 0;
  deletes = 0;

  getFrontier(dataKey: string, key: string): string | null {
    this.gets++;
    return this.values.get(dataKey + '\u0001' + key) ?? null;
  }

  setFrontier(dataKey: string, key: string, value: string): void {
    this.sets++;
    this.values.set(dataKey + '\u0001' + key, value);
  }

  deleteFrontier(dataKey: string, key: string): void {
    this.deletes++;
    this.values.delete(dataKey + '\u0001' + key);
  }
}

describe('规划缓存', () => {
  it('同条件第二次查询直接命中，结果一致', () => {
    const { data, from, to } = makeData();
    const planner = new Planner(data);
    const opt = baseOptions();
    const first = signatures(planner, from, to, opt);
    expect(first.length).toBeGreaterThan(0);
    expect(planner.cacheStats()).toMatchObject({ size: 1, hits: 0, misses: 1 });

    const second = signatures(planner, from, to, opt);
    expect(second).toEqual(first);
    expect(planner.cacheStats()).toMatchObject({ size: 1, hits: 1, misses: 1 });
  });

  it('只改显示条数时复用同一份候选池', () => {
    const { data, from, to } = makeData();
    const planner = new Planner(data);
    const all = signatures(planner, from, to, baseOptions());
    expect(all.length).toBeGreaterThan(1);

    const opt = baseOptions();
    opt.topK = 1;
    const topOne = signatures(planner, from, to, opt);
    expect(topOne.length).toBe(1);
    expect(planner.cacheStats()).toMatchObject({ size: 1, hits: 1, misses: 1 });
  });

  it('命中返回副本，调用方改写不会污染缓存', () => {
    const { data, from, to } = makeData();
    const planner = new Planner(data);
    const opt = baseOptions();
    const first = planner.search(from, to, opt);
    const original = first.journeys[0].legs[0].depAbs;
    first.journeys[0].legs[0].depAbs = -1;
    first.journeys[0].legs.length = 0;

    const second = planner.search(from, to, opt);
    expect(second.journeys[0].legs.length).toBeGreaterThan(0);
    expect(second.journeys[0].legs[0].depAbs).toBe(original);
  });

  it('出发时间窗变化时重新规划，不返回旧结果', () => {
    const { data, from, to } = makeData();
    const planner = new Planner(data);
    const all = planner.search(from, to, baseOptions()).journeys;
    expect(all.some((journey) => journey.legs.some((leg) => leg.code === 'G2'))).toBe(true);

    const opt = baseOptions();
    opt.departLatest = 500;
    const early = planner.search(from, to, opt).journeys;
    expect(early.some((journey) => journey.legs.some((leg) => leg.code === 'G2'))).toBe(false);
    expect(planner.cacheStats()).toMatchObject({ size: 2, misses: 2 });
  });

  it('标签上限变化时按新上限重新规划', () => {
    const { data, from, to } = makeData();
    const planner = new Planner(data);
    planner.search(from, to, baseOptions());
    planner.search(from, to, baseOptions(), { maxLabels: 1 });
    expect(planner.cacheStats()).toMatchObject({ size: 2, misses: 2 });
  });

  it('同一出发站换终点时复用轮次前沿，最终候选仍按终点组装', () => {
    const { data, from, middle, to } = makeData();
    const planner = new Planner(data);
    const opt = baseOptions();

    const viaMiddle = signatures(planner, from, middle, opt);
    expect(viaMiddle).toEqual(freshSignatures(data, from, middle, opt));
    expect(planner.cacheStats()).toMatchObject({
      size: 1,
      misses: 1,
      frontierSize: 1,
      frontierHits: 0,
      frontierMisses: 1,
    });

    const direct = signatures(planner, from, to, opt);
    expect(direct).toEqual(freshSignatures(data, from, to, opt));
    expect(direct.some((signature) => signature.startsWith('T0@') &&
      signature.includes('T2@'))).toBe(true);
    expect(planner.cacheStats()).toMatchObject({
      size: 2,
      misses: 2,
      frontierSize: 1,
      frontierHits: 1,
      frontierMisses: 1,
    });
  });

  it('出发时间窗变化会同时失效前沿与候选池', () => {
    const { data, from, to } = makeData();
    const planner = new Planner(data);
    const all = signatures(planner, from, to, baseOptions());
    expect(all.some((signature) => signature.includes('T1@:'))).toBe(true);

    const opt = baseOptions();
    opt.departLatest = 500;
    const early = signatures(planner, from, to, opt);
    expect(early).toEqual(freshSignatures(data, from, to, opt));
    expect(early).not.toEqual(all);
    expect(planner.cacheStats()).toMatchObject({
      size: 2,
      misses: 2,
      frontierSize: 2,
      frontierHits: 0,
      frontierMisses: 2,
    });
  });

  it('标签上限变化会同时失效前沿与候选池', () => {
    const { data, from, to } = makeData();
    const planner = new Planner(data);
    planner.search(from, to, baseOptions());
    const limited = signatures(planner, from, to, baseOptions(), { maxLabels: 1 });
    expect(limited).toEqual(freshSignatures(data, from, to, baseOptions(), 1));
    expect(planner.cacheStats()).toMatchObject({
      size: 2,
      misses: 2,
      frontierSize: 2,
      frontierHits: 0,
      frontierMisses: 2,
    });
  });

  it('不同起点的前沿缓存有上限，不会无限增长', () => {
    const data = new TimetableData();
    const to = addStation(data, '终点');
    const origins: number[] = [];
    for (let i = 0; i < 5; i++) {
      const from = addStation(data, '起点' + i);
      origins.push(from);
      addTrain(data, 'G' + (i + 1), [[from, 480 + i, 480 + i], [to, 600 + i, 600 + i]]);
    }
    const planner = new Planner(data);
    for (let i = 0; i < origins.length; i++) planner.search(origins[i], to, baseOptions());
    expect(planner.cacheStats()).toMatchObject({
      frontierSize: 2,
      frontierMisses: 5,
    });
  });

  it('跨 Planner 实例从持久层恢复候选池', () => {
    const { data, from, to } = makeData();
    const store = new MemoryPlannerCache();
    const opt = baseOptions();
    const first = signatures(new Planner(data, { cache: store }), from, to, opt);

    const restored = new Planner(data, { cache: store });
    const second = signatures(restored, from, to, opt);
    expect(second).toEqual(first);
    expect(store.sets).toBe(1);
    expect(restored.cacheStats()).toMatchObject({
      hits: 0,
      misses: 1,
      frontierHits: 0,
      frontierMisses: 0,
      persistentHits: 1,
      persistentMisses: 0,
    });
  });

  it('时刻表内容变化后持久缓存失效', () => {
    const { data, from, to } = makeData();
    const store = new MemoryPlannerCache();
    const opt = baseOptions();
    new Planner(data, { cache: store }).search(from, to, opt);

    data.trains[1].dep[0] += 1;
    const changed = new Planner(data, { cache: store });
    expect(signatures(changed, from, to, opt)).toEqual(freshSignatures(data, from, to, opt));
    expect(changed.cacheStats()).toMatchObject({
      persistentHits: 0,
      persistentMisses: 1,
    });
  });

  it('持久层坏数据会被删除并回退到重新规划', () => {
    const store = new MemoryPlannerCache();
    store.get = () => '{bad json';
    const { data, from, to } = makeData();
    const planner = new Planner(data, { cache: store });
    const result = signatures(planner, from, to, baseOptions());
    expect(result).toEqual(freshSignatures(data, from, to, baseOptions()));
    expect(store.deletes).toBe(1);
    expect(planner.cacheStats()).toMatchObject({
      persistentHits: 0,
      persistentMisses: 1,
    });
  });

  it('跨 Planner 实例恢复轮次前沿，换终点仍按当前数据组装', () => {
    const { data, from, middle, to } = makeData();
    const store = new MemoryFrontierCache();
    const opt = baseOptions();

    const first = new Planner(data, { frontierCache: store });
    expect(signatures(first, from, middle, opt))
      .toEqual(freshSignatures(data, from, middle, opt));
    expect(store.sets).toBe(1);

    const second = new Planner(data, { frontierCache: store });
    const direct = signatures(second, from, to, opt);
    expect(direct).toEqual(freshSignatures(data, from, to, opt));
    expect(direct.some((signature) => signature.startsWith('T0@') &&
      signature.includes('T2@'))).toBe(true);
    expect(second.cacheStats()).toMatchObject({
      frontierHits: 0,
      frontierMisses: 1,
      frontierPersistentHits: 1,
      frontierPersistentMisses: 0,
      persistentHits: 0,
      persistentMisses: 0,
    });
  });

  it('时刻表内容变化后轮次前沿失效', () => {
    const { data, from, middle, to } = makeData();
    const store = new MemoryFrontierCache();
    const opt = baseOptions();
    new Planner(data, { frontierCache: store }).search(from, middle, opt);

    data.trains[1].dep[0] += 1;
    const changed = new Planner(data, { frontierCache: store });
    expect(signatures(changed, from, to, opt))
      .toEqual(freshSignatures(data, from, to, opt));
    expect(changed.cacheStats()).toMatchObject({
      frontierPersistentHits: 0,
      frontierPersistentMisses: 1,
    });
  });

  it('轮次前沿坏数据会被删除并回退到重新规划', () => {
    const store = new MemoryFrontierCache();
    store.getFrontier = () => '{bad json';
    const { data, from, to } = makeData();
    const planner = new Planner(data, { frontierCache: store });
    const result = signatures(planner, from, to, baseOptions());
    expect(result).toEqual(freshSignatures(data, from, to, baseOptions()));
    expect(store.deletes).toBe(1);
    expect(planner.cacheStats()).toMatchObject({
      frontierPersistentHits: 0,
      frontierPersistentMisses: 1,
    });
  });

  it('轮次前沿能恢复同城接驳标签', () => {
    const data = new TimetableData();
    const from = addStation(data, '甲');
    const middle = addStation(data, '乙');
    const cityPeer = addStation(data, '丙');
    const to = addStation(data, '丁');
    data.stations[middle].links.push({ to: cityPeer, minutes: 10, source: 'local' });
    addTrain(data, 'G1', [[from, 480, 480], [middle, 540, 540]]);
    addTrain(data, 'G2', [[middle, 560, 560], [to, 660, 660]]);
    addTrain(data, 'G3', [[cityPeer, 600, 600], [to, 700, 700]]);

    const store = new MemoryFrontierCache();
    const opt = baseOptions();
    const first = new Planner(data, { frontierCache: store });
    expect(signatures(first, from, middle, opt))
      .toEqual(freshSignatures(data, from, middle, opt));

    const restored = new Planner(data, { frontierCache: store });
    const actual = signatures(restored, from, to, opt);
    expect(actual).toEqual(freshSignatures(data, from, to, opt));
    expect(restored.cacheStats()).toMatchObject({
      frontierPersistentHits: 1,
      frontierPersistentMisses: 0,
    });
  });
});
