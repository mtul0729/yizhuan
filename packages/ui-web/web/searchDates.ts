/** 日期比较：默认只查当天，开启后同时查前后各一天。 */
import { addDaysIso } from '@train-transfer/core';

export interface DateQuery {
  date: string;
  label: string;
}

export function searchDates(baseDate: string, adjacent: boolean): DateQuery[] {
  if (!adjacent) return [{ date: baseDate, label: '当天' }];
  return [
    { date: addDaysIso(baseDate, -1), label: '前一天' },
    { date: baseDate, label: '当天' },
    { date: addDaysIso(baseDate, 1), label: '后一天' },
  ];
}
