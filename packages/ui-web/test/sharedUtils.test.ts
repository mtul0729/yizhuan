import { describe, expect, it } from 'bun:test';
import { addDaysIso } from '../shared/dates';
import {
  formatDuration,
  isoDate,
  normalizeTrainCode,
  parseHm,
  todayLocalIso,
} from '../shared/text';

describe('UI 共享文本工具', () => {
  it('解析与格式化时长', () => {
    expect(parseHm('07:05')).toBe(425);
    expect(parseHm('')).toBe(-1);
    expect(parseHm('xx:12')).toBe(-1);
    expect(formatDuration(0)).toBe('0分钟');
    expect(formatDuration(65)).toBe('1小时5分钟');
  });

  it('todayLocalIso 使用本地时区', () => {
    const localEarly = new Date(2026, 10, 28, 0, 30, 0);
    expect(todayLocalIso(localEarly)).toBe('2026-11-28');
    expect(isoDate(localEarly)).toBe('2026-11-28');
  });

  it('规范车次并平移日期', () => {
    expect(normalizeTrainCode('g1/2 [x]')).toBe('G1');
    expect(normalizeTrainCode('1234')).toBe('N1234');
    expect(addDaysIso('2026-11-30', 1)).toBe('2026-12-01');
    expect(addDaysIso('2026-01-01', -1)).toBe('2025-12-31');
    expect(addDaysIso('bad', 1)).toBe('');
  });
});
