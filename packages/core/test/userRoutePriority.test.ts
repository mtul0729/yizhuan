import { describe, expect, it } from 'bun:test';
import { AppSettings } from '../src/settings';
import type { TimetableRecord } from '../src/types';
import {
  buildUserPairs,
  collectUserStations,
  orderStationsByUserFirst,
  mergeMissingUserStations,
  USER_STATION_LIMIT,
} from '../src/userRoutePriority';

/** 构造只含站名与时刻的中间车次记录。 */
function makeRecord(code: string, stations: string[]): TimetableRecord {
  return {
    trainIndex: 0,
    displayName: code,
    typeChar: 'G',
    typeRank: 0,
    numberValue: 1,
    tail: '',
    stationLines: stations.map((name) => name + '\t08:00\t08:02'),
  };
}

describe('buildUserPairs', () => {
  it('当前输入 + 历史按索引配对，并过滤空项与重复项', () => {
    const settings = new AppSettings();
    settings.fromStation = '石家庄';
    settings.toStation = '北京朝阳';
    settings.fromHistory = ['A', 'B', 'A', 'C', ''];
    settings.toHistory = ['X', 'Y', 'X', 'Z', 'Q'];
    expect(buildUserPairs(settings)).toEqual([
      { from: '石家庄', to: '北京朝阳' },
      { from: 'A', to: 'X' },
      { from: 'B', to: 'Y' },
      { from: 'C', to: 'Z' },
    ]);
  });

  it('最多 16 对，且忽略只有一侧的当前输入', () => {
    const settings = new AppSettings();
    settings.fromStation = 'A';
    settings.toStation = '';
    settings.fromHistory = Array.from({ length: 20 }, (_, i) => 'F' + i);
    settings.toHistory = Array.from({ length: 20 }, (_, i) => 'T' + i);
    const pairs = buildUserPairs(settings);
    expect(pairs.length).toBe(16);
    expect(pairs[0]).toEqual({ from: 'F0', to: 'T0' });
  });
});

describe('collectUserStations', () => {
  it('直达车次提取起终点及区间内沿途站', () => {
    const records = [
      makeRecord('G1', ['A', 'B', 'C', 'D']),
      makeRecord('G2', ['A', 'E', 'C']),
      makeRecord('G3', ['F', 'G', 'H']),
    ];
    const stations = collectUserStations(records, [{ from: 'A', to: 'C' }]);
    expect(stations.has('A')).toBe(true);
    expect(stations.has('C')).toBe(true);
    expect(stations.has('B')).toBe(true);
    expect(stations.has('E')).toBe(true);
    expect(stations.has('D')).toBe(false);
    expect(stations.has('G')).toBe(false);
  });

  it('无直达时按频次选两侧共有的中转站（最多 8 个）', () => {
    const records = [
      makeRecord('G1', ['A', 'X', 'M1', 'M2', 'M3', 'M4', 'M5', 'M6', 'M7', 'M8', 'M9']),
      makeRecord('G2', ['X', 'Y']),
      makeRecord('G3', ['B', 'M9', 'M8', 'M7', 'M6', 'M5', 'M4', 'M3', 'M2', 'M1', 'Z']),
    ];
    const stations = collectUserStations(records, [{ from: 'A', to: 'B' }]);
    expect(stations.has('A')).toBe(true);
    expect(stations.has('B')).toBe(true);
    // M1~M9 均出现在两侧车次中，按频次排序取前 8 个；X/Y/Z 只在一侧。
    const candidates = ['M1', 'M2', 'M3', 'M4', 'M5', 'M6', 'M7', 'M8', 'M9']
      .filter((name) => stations.has(name));
    expect(candidates.length).toBe(8);
    expect(stations.has('X')).toBe(false);
    expect(stations.has('Y')).toBe(false);
    expect(stations.has('Z')).toBe(false);
  });

  it('真实地点对 石家庄→北京朝阳 能提取沿途站', () => {
    const records = [
      makeRecord('G6728', ['石家庄', '保定东', '北京西', '北京朝阳']),
      makeRecord('G12', ['石家庄', '邯郸东', '北京西']),
    ];
    const stations = collectUserStations(records, [{ from: '石家庄', to: '北京朝阳' }]);
    expect(stations.has('石家庄')).toBe(true);
    expect(stations.has('北京朝阳')).toBe(true);
    expect(stations.has('保定东')).toBe(true);
    expect(stations.has('北京西')).toBe(true);
    expect(stations.has('邯郸东')).toBe(false);
  });

  it('总数不超过 60，忽略空站名与空白输入', () => {
    const records: TimetableRecord[] = [];
    for (let i = 0; i < 30; i++) {
      records.push(makeRecord('G' + i, ['F' + i, 'V' + i, 'T' + i, '']));
    }
    const pairs = Array.from({ length: 30 }, (_, i) => ({ from: 'F' + i, to: 'T' + i }));
    const stations = collectUserStations(records, pairs);
    expect(stations.size).toBeLessThanOrEqual(USER_STATION_LIMIT);
    expect([...stations].every((name) => name.length > 0)).toBe(true);
    expect(collectUserStations(records, [])).toEqual(new Set<string>());
    expect(collectUserStations([], [{ from: ' ', to: '' }])).toEqual(new Set<string>());
  });
});

describe('orderStationsByUserFirst', () => {
  it('用户相关站、区域站、其余站三段有序，组内保持频率顺序', () => {
    const ranked = ['广州南', '北京南', '上海虹桥', '沈阳北', '成都东', '武汉', '天津西', '上海虹桥'];
    const result = orderStationsByUserFirst(ranked, new Set(['上海虹桥', '成都东']));
    expect(result).toEqual(['上海虹桥', '成都东', '北京南', '沈阳北', '天津西', '广州南', '武汉']);
  });

  it('用户站即使属于重点区域也只计入第一段，且总数受上限约束', () => {
    const ranked = Array.from({ length: 260 }, (_, i) => '站' + i);
    ranked[0] = '北京南';
    const result = orderStationsByUserFirst(ranked, new Set(['站5', '北京南']), 200);
    expect(result.length).toBe(200);
    expect(result[0]).toBe('北京南');
    expect(result[1]).toBe('站5');
    expect(result.slice(2).every((name) => name !== '北京南' && name !== '站5')).toBe(true);
  });

  it('空集合与空列表保持原有区域排序逻辑', () => {
    expect(orderStationsByUserFirst(['广州南', '北京南', '上海'], new Set<string>()))
      .toEqual(['北京南', '广州南', '上海']);
    expect(orderStationsByUserFirst([], new Set<string>())).toEqual([]);
  });
});

describe('mergeMissingUserStations', () => {
  it('表外用户站补到列表头部，并在三段排序中位于频率榜用户站之前', () => {
    const ranked = ['北京', '天津南'];
    const user = new Set(['临客专属站', '北京']);
    const candidates = mergeMissingUserStations(ranked, user);
    expect(candidates).toEqual(['临客专属站', '北京', '天津南']);
    const ordered = orderStationsByUserFirst(candidates, user);
    expect(ordered[0]).toBe('临客专属站');
    expect(ordered[1]).toBe('北京');
    expect(ordered).toContain('天津南');
  });

  it('差集为空时输出与输入一致，且不重复补入', () => {
    const ranked = ['北京', '天津南'];
    expect(mergeMissingUserStations(ranked, new Set(['北京', '天津南']))).toEqual(ranked);
    expect(mergeMissingUserStations(ranked, new Set<string>())).toEqual(ranked);
  });

  it('补入表外站后总数仍受 200 上限约束', () => {
    const ranked = Array.from({ length: 200 }, (_, i) => '站' + i);
    const user = new Set(Array.from({ length: 30 }, (_, i) => '表外' + i));
    const candidates = mergeMissingUserStations(ranked, user);
    expect(candidates.length).toBe(230);
    const ordered = orderStationsByUserFirst(candidates, user);
    expect(ordered.length).toBe(200);
    expect(ordered.slice(0, 30).every((name) => user.has(name))).toBe(true);
  });
});
