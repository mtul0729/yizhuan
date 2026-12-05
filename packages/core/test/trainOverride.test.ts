/** 单趟覆盖与整日正文的合并：替换、追加、元数据边界与幂等输入。 */
import { describe, expect, it } from 'bun:test';
import {
  applyTrainOverrides,
  isTrainCodeLine,
  normalizeTrainBlock,
} from '../src/trainOverride';

function timetable(): string {
  return [
    '离线数据版本：test',
    '开行日期：2026/12/07',
    '共计2趟',
    '',
    '@train_no 240000G1',
    'G1',
    '甲站\t08:00\t08:00\tJIA',
    '乙站\t10:00\t10:00\tYIZ',
    '',
    'G2',
    '甲站\t09:00\t09:00\tJIA',
    '丙站\t11:00\t11:00\tBIN',
  ].join('\n');
}

describe('applyTrainOverrides', () => {
  it('没有覆盖时原样返回', () => {
    expect(applyTrainOverrides(timetable(), [])).toBe(timetable());
  });

  it('替换同车次块，保留车次行前的元数据边界', () => {
    const merged = applyTrainOverrides(timetable(), [{
      trainCode: 'G1',
      text: 'G1\n甲站\t08:10\t08:10\n丁站\t09:30\t09:30\n乙站\t10:20\t10:20',
    }]);
    expect(merged).toContain('G1\n甲站\t08:10\t08:10\n丁站\t09:30\t09:30\n乙站\t10:20\t10:20');
    expect(merged).not.toContain('乙站\t10:00\t10:00');
    expect(merged).toContain('G2\n甲站\t09:00\t09:00\tJIA\n丙站\t11:00\t11:00\tBIN');
  });

  it('保留覆盖块自带的 @train_no 与 @cancelled', () => {
    const merged = applyTrainOverrides(timetable(), [{
      trainCode: 'G1',
      text: '@cancelled\n@train_no 240000G9\nG1\n甲站\t08:00\t08:00\n乙站\t10:00\t10:00',
    }]);
    expect(merged).toContain('@cancelled\n@train_no 240000G9\nG1\n');
    expect(merged).not.toContain('240000G1');
  });

  it('缺失车次追加到末尾', () => {
    const merged = applyTrainOverrides(timetable(), [{
      trainCode: 'G9',
      text: 'G9\n甲站\t12:00\t12:00\n丁站\t13:00\t13:00',
    }]);
    expect(merged.trimEnd().endsWith('G9\n甲站\t12:00\t12:00\n丁站\t13:00\t13:00')).toBe(true);
    expect(merged).toContain('G1\n甲站\t08:00\t08:00');
  });

  it('重复车次以最后一条为准，空正文忽略', () => {
    const merged = applyTrainOverrides(timetable(), [
      { trainCode: 'G2', text: 'G2\n甲站\t09:30\t09:30\n丙站\t11:30\t11:30' },
      { trainCode: 'G2', text: 'G2\n甲站\t09:40\t09:40\n丙站\t11:40\t11:40' },
      { trainCode: 'G3', text: '   ' },
    ]);
    expect(merged).toContain('09:40');
    expect(merged).not.toContain('09:30');
    expect(merged).not.toContain('G3');
  });
});

describe('normalizeTrainBlock', () => {
  it('去 BOM、统一 LF、去首尾空行', () => {
    expect(normalizeTrainBlock('\uFEFF\r\nG1\r\n甲站\t08:00\t08:00\r\n\r\n'))
      .toBe('G1\n甲站\t08:00\t08:00');
  });
});

describe('isTrainCodeLine', () => {
  it('区分车次行与表头', () => {
    expect(isTrainCodeLine('G1')).toBe(true);
    expect(isTrainCodeLine('1461')).toBe(true);
    expect(isTrainCodeLine('G1/G2')).toBe(true);
    expect(isTrainCodeLine('开行日期：2026/12/07')).toBe(false);
    expect(isTrainCodeLine('甲站\t08:00\t08:00')).toBe(false);
  });
});
