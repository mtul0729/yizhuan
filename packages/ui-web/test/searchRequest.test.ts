import { describe, expect, it } from 'bun:test';
import { PRODUCT_MAX_TRANSFERS, resolveSearchOptions, type StationLookup } from '@train-transfer/core';
import { buildSearchRequest } from '../web/searchRequest';
import { state, type AppState } from '../web/state';

const stations: StationLookup = {
  findStation(name: string): number {
    if (name === '北京南') return 1;
    if (name === '北京') return 2;
    return -1;
  },
};

function build(overrides: Partial<AppState>) {
  return buildSearchRequest({ ...state, ...overrides });
}

describe('UI 搜索请求适配', () => {
  it('全软卧开关映射到引擎字段', () => {
    const request = build({ excludeSoftOnly: true });
    expect(request.excludeAllSoftSleeper).toBe(true);
    expect(resolveSearchOptions(request, stations).excludeAllSoftSleeper).toBe(true);
  });

  it('目的城市展开映射到请求与引擎字段', () => {
    const request = build({ includeSameCityAtDestination: true });
    expect(request.includeSameCityAtDestination).toBe(true);
    expect(resolveSearchOptions(request, stations).includeSameCityAtDestination).toBe(true);
  });

  it('到达锚点与隔夜换乘映射到请求与引擎字段', () => {
    const request = build({
      arriveSameDay: true,
      arriveBefore: '12:00',
      allowOvernightTransfer: true,
    });
    expect(request.arrivalMustBeSameDay).toBe(true);
    expect(request.arrivalMustBeNextDay).toBe(false);
    expect(request.allowOvernightTransfer).toBe(true);
    const options = resolveSearchOptions(request, stations);
    expect(options.arriveSameDay).toBe(true);
    expect(options.allowOvernightTransfer).toBe(true);
  });

  it('缺省时沿用产品默认值', () => {
    const options = resolveSearchOptions(build({}), stations);
    expect(options.maxTransfers).toBe(PRODUCT_MAX_TRANSFERS);
    expect(options.minTransferMinutes).toBe(15);
    expect(options.topK).toBe(50);
    expect(options.maxArrivalDays).toBe(4);
  });

  it('不限出发时间覆盖起止时间', () => {
    const request = build({
      anyTime: true,
      departTime: '08:00',
      departTimeLatest: '10:30',
    });
    const options = resolveSearchOptions(request, stations);
    expect(options.anyTime).toBe(true);
    expect(options.departEarliest).toBe(0);
    expect(options.departLatest).toBe(1439);
  });

  it('必经站开关决定是否复用换乘站文本', () => {
    const request = build({
      transferText: '北京南，北京站',
      restrictTransfers: true,
      mustPass: false,
    });
    expect(request.transferStations).toEqual(['北京南', '北京站']);
    expect(request.mustPassStations).toEqual([]);
    expect(request.restrictTransfersToStations).toBe(true);

    const mustPass = build({ transferText: '北京南 北京', mustPass: true });
    expect(mustPass.mustPassStations).toEqual(['北京南', '北京']);
  });

  it('车型勾选决定请求中的车型集合', () => {
    expect(build({ types: 'GDX' }).allowedTypes).toEqual(['G', 'D', 'X']);
  });
});
