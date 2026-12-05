import { describe, expect, it } from 'bun:test';
import {
  normalizeStationName,
  splitCandidates,
  splitStopCandidates,
  stopIndex,
  stopDayOffset,
} from '../server/online/seatChange';

describe('车内换座停站切分', () => {
  const stops = ['北京南', '济南西', '徐州东', '南京南', '上海虹桥'];

  it('站名匹配容忍“站”后缀', () => {
    expect(normalizeStationName('上海虹桥站')).toBe('上海虹桥');
    expect(stopIndex(stops, '南京南站')).toBe(3);
    expect(stopIndex(stops, '不存在的站')).toBe(-1);
  });

  it('优选中点附近的切分站，并限制数量', () => {
    expect(splitCandidates(stops, '北京南', '上海虹桥', 2)).toEqual([
      '徐州东',
      '济南西',
    ]);
    expect(splitCandidates(stops, '北京南', '上海虹桥', 3)).toEqual([
      '徐州东',
      '济南西',
      '南京南',
    ]);
  });

  it('没有中途停站或方向相反时返回空', () => {
    expect(splitCandidates(['北京南', '上海虹桥'], '北京南', '上海虹桥')).toEqual([]);
    expect(splitCandidates(stops, '上海虹桥', '北京南')).toEqual([]);
    expect(splitCandidates(stops, '北京南', '不存在')).toEqual([]);
  });

  it('解析停站时刻的日期前缀', () => {
    expect(stopDayOffset('06:08')).toBe(0);
    expect(stopDayOffset('次日01:30')).toBe(1);
    expect(stopDayOffset('第3天02:00')).toBe(2);
    expect(stopDayOffset('—')).toBe(0);
  });

  it('切分站保留日期偏移', () => {
    const dated = [
      { station: '北京南', dayOffset: 0 },
      { station: '济南西', dayOffset: 0 },
      { station: '南京南', dayOffset: 1 },
      { station: '上海虹桥', dayOffset: 1 },
    ];
    expect(splitStopCandidates(dated, '北京南', '上海虹桥', 3)).toEqual([
      { station: '济南西', dayOffset: 0 },
      { station: '南京南', dayOffset: 1 },
    ]);
  });
});
