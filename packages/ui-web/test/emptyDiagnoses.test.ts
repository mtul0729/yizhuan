import { describe, expect, test } from 'bun:test';
import { emptyDiagnoses, type EmptyDiagnosisInput } from '../web/emptyDiagnoses';

const cities = [
  { name: '北京', stations: ['北京', '北京南', '北京西', '北京朝阳'] },
  { name: '上海', stations: ['上海', '上海虹桥', '上海南'] },
];

function input(overrides: Partial<EmptyDiagnosisInput> = {}): EmptyDiagnosisInput {
  return {
    from: '上海',
    to: '北京',
    fromCity: '上海',
    toCity: '北京',
    includeSameCityAtStart: true,
    includeSameCityAtDestination: true,
    cities,
    maxTransfers: 3,
    departTime: '07:00',
    departTimeLatest: '23:59',
    anyTime: false,
    types: 'GDCSTKZNVY',
    banned: '',
    excludeNoHardSeat: false,
    excludeSoftOnly: false,
    adjacentDates: false,
    ...overrides,
  };
}

describe('0 结果排查建议', () => {
  test('指定车站时建议改成城市', () => {
    const hints = emptyDiagnoses(
      input({
        from: '上海虹桥',
        fromCity: '',
        includeSameCityAtStart: false,
        to: '北京南',
        toCity: '',
        includeSameCityAtDestination: false,
      }),
    );
    expect(hints[0]).toContain('上海虹桥');
    expect(hints[0]).toContain('城市「上海」');
    expect(hints[1]).toContain('城市「北京」');
  });

  test('直达限制与窄时间窗给出对应建议', () => {
    const hints = emptyDiagnoses(
      input({ maxTransfers: 0, departTime: '08:00', departTimeLatest: '10:00' }),
    );
    expect(hints.some((item) => item.includes('0 次换乘'))).toBe(true);
    expect(hints.some((item) => item.includes('2 小时'))).toBe(true);
  });

  test('筛选条件与日期比较提示', () => {
    const hints = emptyDiagnoses(input({ banned: 'G1', adjacentDates: true }));
    expect(hints.some((item) => item.includes('筛选'))).toBe(true);
    expect(hints.some((item) => item.includes('前一天、当天、后一天'))).toBe(true);
    expect(hints.length).toBeLessThanOrEqual(4);
  });
});
