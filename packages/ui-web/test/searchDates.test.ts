import { describe, expect, it } from 'bun:test';
import { searchDates } from '../web/searchDates';

describe('日期比较', () => {
  it('关闭时只查当天', () => {
    expect(searchDates('2026-12-05', false)).toEqual([
      { date: '2026-12-05', label: '当天' },
    ]);
  });

  it('开启后按前后一天排序，并跨月', () => {
    expect(searchDates('2026-12-01', true)).toEqual([
      { date: '2026-11-30', label: '前一天' },
      { date: '2026-12-01', label: '当天' },
      { date: '2026-12-02', label: '后一天' },
    ]);
  });
});
