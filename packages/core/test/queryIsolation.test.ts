/** 候选 4：查询之间不共享可变状态，调用方选项不被搜索过程改写。 */
import { afterEach, describe, expect, it, spyOn } from 'bun:test';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { NodeBridge } from './nodeBridge';
import { MultiTransferSearch } from '../src/multiTransfer';
import { Planner } from '../src/planner';
import { SeatRules } from '../src/seatRules';
import { SearchEngine } from '../src/searchEngine';
import { ServiceCalendar } from '../src/serviceCalendar';
import {
  DESKTOP_PROFILE, MOBILE_PROFILE, MultiOptions, SearchOptions,
} from '../src/types';

const here = path.dirname(fileURLToPath(import.meta.url));
const dataDir = path.resolve(here, '../../../data/base');

async function initEngine(): Promise<SearchEngine> {
  const engine = new SearchEngine();
  await engine.init(new NodeBridge(), dataDir, { platforms: false });
  return engine;
}

function multiOptions(): MultiOptions {
  const opt = new MultiOptions();
  opt.maxTransfers = 2;
  opt.minTransfers = 2;
  opt.minTransferMinutes = 8;
  opt.topK = 12;
  opt.anyTime = true;
  opt.maxExpandedStates = 500_000;
  opt.beamWidth = 40;
  opt.searchSeconds = 30;
  return opt;
}

function stationId(engine: SearchEngine, name: string): number {
  const id = engine.getData().stations.findIndex((station) => station.name === name);
  if (id < 0) throw new Error('测试数据缺少车站：' + name);
  return id;
}

describe('查询状态隔离', () => {
  afterEach(() => {
    ServiceCalendar.clearCache();
  });

  it('同一多换乘实例切换目的地后，结果与全新实例一致', async () => {
    const engine = await initEngine();
    const shared = new MultiTransferSearch(engine.getData());

    shared.search(stationId(engine, '上海虹桥'), stationId(engine, '北京南'), multiOptions());
    const reused = shared.search(
      stationId(engine, '上海虹桥'), stationId(engine, '成都东'), multiOptions(),
    );
    const fresh = new MultiTransferSearch(engine.getData()).search(
      stationId(engine, '上海虹桥'), stationId(engine, '成都东'), multiOptions(),
    );

    expect(reused.journeys.map((journey) => journey.signature()))
      .toEqual(fresh.journeys.map((journey) => journey.signature()));
  }, 180000);

  it('搜索不把卧铺规则与屏蔽车次写回调用方选项', async () => {
    const engine = await initEngine();
    const opt = new SearchOptions();
    opt.maxTransfers = 1;
    opt.topK = 5;
    opt.anyTime = true;
    opt.banned = ['Z9'];

    await engine.search('北京南', '上海虹桥', opt, DESKTOP_PROFILE);

    expect(opt.bedRules).toBeNull();
    expect(opt.banned).toEqual(['Z9']);
  }, 180000);

  it('并发搜索不会清除另一条查询的紧凑换乘标记', async () => {
    const bridge = new NodeBridge();
    bridge.capabilities.canNetwork = true;
    const engine = new SearchEngine();
    await engine.init(bridge, dataDir, { platforms: false });

    let reachedGate!: () => void;
    let releaseGate!: () => void;
    const atGate = new Promise<void>((resolve) => {
      reachedGate = resolve;
    });
    const gate = new Promise<void>((resolve) => {
      releaseGate = resolve;
    });
    const spy = spyOn(ServiceCalendar, 'findStopped').mockImplementation(async () => {
      reachedGate();
      await gate;
      return new Set<string>();
    });

    try {
      const opt = new SearchOptions();
      opt.maxTransfers = 2;
      opt.topK = 10;
      opt.anyTime = true;
      const slow = engine.search(
        '上海虹桥', '成都东', opt, DESKTOP_PROFILE,
        { slack: 8, travelDate: new Date(2026, 10, 30) },
      );
      await atGate;

      const other = new SearchOptions();
      other.maxTransfers = 1;
      other.topK = 5;
      other.anyTime = true;
      await engine.search('北京南', '上海虹桥', other, DESKTOP_PROFILE);

      releaseGate();
      const outcome = await slow;
      expect(outcome.views.some((view) => view.tight !== null)).toBe(true);
    } finally {
      releaseGate();
      spy.mockRestore();
    }
  }, 180000);

  it('并发搜索不会把另一档性能配置的标签上限带进本次规划', async () => {
    const engine = await initEngine();
    let loadCalls = 0;
    let releaseLoads!: () => void;
    const loadGate = new Promise<void>((resolve) => {
      releaseLoads = resolve;
    });
    const originalLoad = SeatRules.load;
    const loadSpy = spyOn(SeatRules, 'load').mockImplementation(async (
      ...args: Parameters<typeof SeatRules.load>
    ) => {
      loadCalls++;
      if (loadCalls === 2) releaseLoads();
      await loadGate;
      return originalLoad(...args);
    });

    const seenLabels: Array<number | undefined> = [];
    const plannerSpy = spyOn(Planner.prototype, 'search').mockImplementation(function (
      this: Planner,
      _fromId: number,
      _toId: number,
      _opt: SearchOptions,
      profile?: { maxLabels: number },
    ) {
      seenLabels.push(profile?.maxLabels);
      return { journeys: [], stats: '' };
    });

    try {
      const desktop = new SearchOptions();
      desktop.maxTransfers = 1;
      desktop.anyTime = true;
      const mobile = new SearchOptions();
      mobile.maxTransfers = 1;
      mobile.anyTime = true;

      await Promise.all([
        engine.search('北京南', '上海虹桥', desktop, DESKTOP_PROFILE),
        engine.search('北京南', '上海虹桥', mobile, MOBILE_PROFILE),
      ]);

      expect(seenLabels.sort((a, b) => a - b))
        .toEqual([MOBILE_PROFILE.maxLabels, DESKTOP_PROFILE.maxLabels].sort((a, b) => a - b));
    } finally {
      loadSpy.mockRestore();
      plannerSpy.mockRestore();
    }
  }, 180000);
});
