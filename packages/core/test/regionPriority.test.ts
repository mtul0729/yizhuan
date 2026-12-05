import { describe, expect, it } from 'bun:test';
import {
  isRegionPriorityStation,
  orderStationsByRegion,
  REGION_PRIORITY_PREFIXES,
} from '../src/regionPriority';

describe('isRegionPriorityStation', () => {
  it('识别京津冀与东北重点车站', () => {
    const priority = [
      '北京南', '沈阳北', '哈尔滨西', '石家庄', '天津西', '长春', '公主岭', '梅河口',
    ];
    for (const name of priority) {
      expect(isRegionPriorityStation(name), name).toBe(true);
    }
  });

  it('不误判其他地区车站（含江苏滨海各站）', () => {
    const others = [
      '广州南', '上海虹桥', '成都东', '武汉', '西安北', '深圳北',
      '滨海', '滨海北', '滨海西', '滨海港',
    ];
    for (const name of others) {
      expect(isRegionPriorityStation(name), name).toBe(false);
    }
  });

  it('覆盖重点区域前缀且忽略首尾空白', () => {
    for (const prefix of REGION_PRIORITY_PREFIXES) {
      expect(isRegionPriorityStation(prefix), prefix).toBe(true);
      expect(isRegionPriorityStation('  ' + prefix + '  '), prefix).toBe(true);
    }
    expect(isRegionPriorityStation('')).toBe(false);
    expect(isRegionPriorityStation('   ')).toBe(false);
  });

  it('匹配多个前缀的车站只计一次（谓词为布尔值）', () => {
    expect(isRegionPriorityStation('唐山北')).toBe(true);
    expect(isRegionPriorityStation('石家庄东')).toBe(true);
    expect(isRegionPriorityStation('天津西')).toBe(true);
  });
});

describe('orderStationsByRegion', () => {
  it('重点区域车站排在前，组内保持原频率顺序', () => {
    const ranked = [
      '广州南', '北京南', '上海虹桥', '沈阳北', '成都东',
      '天津西', '哈尔滨西', '长春', '武汉', '石家庄',
    ];
    expect(orderStationsByRegion(ranked)).toEqual([
      '北京南', '沈阳北', '天津西', '哈尔滨西', '长春', '石家庄',
      '广州南', '上海虹桥', '成都东', '武汉',
    ]);
  });

  it('总数不超过 200，且截断后仍是重点区域优先', () => {
    const ranked: string[] = [];
    for (let i = 0; i < 260; i++) {
      ranked.push(i % 2 === 0 ? '广州南' + i : '北京南' + i);
    }
    const result = orderStationsByRegion(ranked);
    expect(result.length).toBe(200);
    const priorityCount = result.filter(isRegionPriorityStation).length;
    expect(priorityCount).toBe(130);
    expect(result.slice(0, priorityCount).every(isRegionPriorityStation)).toBe(true);
    expect(result.slice(priorityCount).every((name) => !isRegionPriorityStation(name))).toBe(true);
    const expected = ranked.filter(isRegionPriorityStation)
      .concat(ranked.filter((name) => !isRegionPriorityStation(name)))
      .slice(0, 200);
    expect(result).toEqual(expected);
  });

  it('支持自定义更小的上限与空输入', () => {
    expect(orderStationsByRegion(['广州南', '北京南', '沈阳北'], 2)).toEqual(['北京南', '沈阳北']);
    expect(orderStationsByRegion([])).toEqual([]);
  });
});
