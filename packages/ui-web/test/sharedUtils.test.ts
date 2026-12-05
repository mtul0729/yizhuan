import { describe, expect, it } from 'bun:test';
import { addDaysIso } from '../shared/dates';
import { parseManualClock } from '../shared/manualStops';
import { AppSettings } from '../shared/settings';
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

  it('解析手动补站时间', () => {
    expect(parseManualClock('00:30')).toEqual({ ok: true, clock: 30, day: -1 });
    expect(parseManualClock('次日00:30')).toEqual({ ok: true, clock: 30, day: 1 });
    expect(parseManualClock('第2天08:05')).toEqual({ ok: true, clock: 485, day: 2 });
    expect(parseManualClock('+1 23:59')).toEqual({ ok: true, clock: 1439, day: 1 });
    expect(parseManualClock('24:00')).toEqual({ ok: false, clock: -1, day: -1 });
    expect(parseManualClock('bad')).toEqual({ ok: false, clock: -1, day: -1 });
  });

  it('设置 INI 往返保留布尔、数字与历史', () => {
    const settings = new AppSettings();
    settings.fromStation = '北京南';
    settings.maxTransfers = 2;
    settings.arriveNextDay = true;
    settings.anyTime = true;
    settings.banned = 'G1\nG2';
    settings.fromHistory = ['北京南', '上海虹桥'];
    const parsed = AppSettings.fromText(settings.toText());
    expect(parsed.fromStation).toBe('北京南');
    expect(parsed.maxTransfers).toBe(2);
    expect(parsed.arriveNextDay).toBe(true);
    expect(parsed.anyTime).toBe(true);
    expect(parsed.banned).toBe('G1\nG2');
    expect(parsed.fromHistory).toEqual(['北京南', '上海虹桥']);
  });
});
