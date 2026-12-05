import { describe, expect, it } from 'bun:test';
import {
  PRODUCT_SEARCH_DEFAULTS,
  SearchRequestError,
  createSearchRequest,
  resolveSearchOptions,
  type SearchRequest,
  type StationLookup,
} from '../src/index';

const stations: StationLookup = {
  findStation(name: string): number {
    const ids = new Map([
      ['北京', 1],
      ['北京南', 2],
      ['广州', 3],
    ]);
    return ids.get(name.trim()) ?? -1;
  },
};

describe('统一搜索请求', () => {
  it('产品默认值集中在一处', () => {
    const options = resolveSearchOptions({}, stations);
    expect(options.maxArrivalDays).toBe(4);
    expect(options.topK).toBe(50);
    expect(options.maxTransfers).toBe(PRODUCT_SEARCH_DEFAULTS.maxTransfers);
    expect(options.minTransferMinutes).toBe(
      PRODUCT_SEARCH_DEFAULTS.minTransferMinutes,
    );
    expect([...options.allowedTypes]).toEqual(PRODUCT_SEARCH_DEFAULTS.allowedTypes);
  });

  const mappings: Array<{
    name: string;
    request: Partial<SearchRequest>;
    check: (options: ReturnType<typeof resolveSearchOptions>) => void;
  }> = [
    {
      name: '数量与换乘',
      request: { maxTransfers: 3, minTransferMinutes: 8, resultLimit: 12 },
      check: (options) => {
        expect(options.maxTransfers).toBe(3);
        expect(options.minTransferMinutes).toBe(8);
        expect(options.topK).toBe(12);
      },
    },
    {
      name: '时间窗与次日',
      request: {
        earliestDeparture: 420,
        latestDeparture: 1080,
        earliestArrival: 60,
        latestArrival: 1320,
        arrivalMustBeNextDay: true,
      },
      check: (options) => {
        expect(options.departEarliest).toBe(420);
        expect(options.departLatest).toBe(1080);
        expect(options.arriveEarliest).toBe(60);
        expect(options.arriveLatest).toBe(1320);
        expect(options.arriveNextDay).toBe(true);
      },
    },
    {
      name: '不限出发时间覆盖时间窗',
      request: {
        anyDepartureTime: true,
        earliestDeparture: 420,
        latestDeparture: 1080,
      },
      check: (options) => {
        expect(options.anyTime).toBe(true);
        expect(options.departEarliest).toBe(0);
        expect(options.departLatest).toBe(1439);
      },
    },
    {
      name: '筛选开关',
      request: {
        allowedTypes: ['g', 'D', 'G'],
        bannedTrainNumbers: ['G1-99', ' K1 '],
        includeSameCityAtOrigin: true,
        includeSameCityAtDestination: true,
        excludeNoHardSeat: true,
        excludeAllSoftSleeper: true,
      },
      check: (options) => {
        expect([...options.allowedTypes]).toEqual(['G', 'D']);
        expect(options.banned).toEqual(['G1-99', 'K1']);
        expect(options.includeSameCityAtStart).toBe(true);
        expect(options.includeSameCityAtDestination).toBe(true);
        expect(options.excludeNoHardSeat).toBe(true);
        expect(options.excludeAllSoftSleeper).toBe(true);
      },
    },
    {
      name: '日期、同城与出发时间',
      request: {
        maxArrivalDays: 5,
        allowSameCityTransfer: false,
        startMinutes: 540,
      },
      check: (options) => {
        expect(options.maxArrivalDays).toBe(5);
        expect(options.allowSameCityTransfer).toBe(false);
        expect(options.startMinutes).toBe(540);
      },
    },
  ];

  for (const item of mappings) {
    it('映射字段：' + item.name, () => {
      const request = createSearchRequest(item.request);
      item.check(resolveSearchOptions(request, stations));
    });
  }

  it('站名后缀归一、去重，并生成换乘说明', () => {
    const request = createSearchRequest({
      transferStations: ['北京站', '北京火车站', '北京'],
      mustPassStations: ['广州车站', '广州站'],
      restrictTransfersToStations: true,
    });
    const options = resolveSearchOptions(request, stations);
    expect([...options.transferStations]).toEqual([1]);
    expect(options.mustPassStations).toEqual([3]);
    expect(options.restrictTransfers).toBe(true);
    expect(options.transferNote).toBe('北京站、北京火车站、北京');
  });

  const invalid: Array<{
    name: string;
    request: Record<string, unknown>;
    message: string;
  }> = [
    { name: '中转次数超过产品上限', request: { maxTransfers: 4 }, message: 'maxTransfers' },
    { name: '结果数量不是整数', request: { resultLimit: 2.5 }, message: 'resultLimit' },
    { name: '时间越界', request: { latestDeparture: 1440 }, message: 'latestDeparture' },
    { name: '车型不是单字母', request: { allowedTypes: ['GG'] }, message: 'allowedTypes' },
    { name: '布尔字段类型错误', request: { excludeAllSoftSleeper: 1 }, message: 'excludeAllSoftSleeper' },
    { name: '站名列表类型错误', request: { transferStations: '北京' }, message: 'transferStations' },
  ];

  for (const item of invalid) {
    it('拒绝非法请求：' + item.name, () => {
      expect(() => resolveSearchOptions(item.request as Partial<SearchRequest>, stations))
        .toThrow(SearchRequestError);
      expect(() => resolveSearchOptions(item.request as Partial<SearchRequest>, stations))
        .toThrow(item.message);
    });
  }

  it('只允许指定换乘站时，找不到站名直接报错', () => {
    expect(() => resolveSearchOptions({
      transferStations: ['不存在'],
      restrictTransfersToStations: true,
    }, stations)).toThrow('找不到换乘站：不存在');
  });

  it('必经站找不到时报错', () => {
    expect(() => resolveSearchOptions({
      mustPassStations: ['不存在'],
    }, stations)).toThrow('找不到必经站：不存在');
  });
});
