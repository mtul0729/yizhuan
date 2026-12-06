import { describe, expect, it } from 'bun:test';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const dataDir = path.resolve(here, '../../../data/base');

function readLines(name: string): string[] {
  return fs.readFileSync(path.join(dataDir, name), 'utf8')
    .replace(/^\uFEFF/, '').split(/\r?\n/);
}

const hasData = fs.existsSync(path.join(dataDir, '同城车站.txt'));

describe.skipIf(!hasData)('同城车站数据文件格式', () => {
  it('显式表为 3 列 Tab 分隔且带 BOM', () => {
    const raw = fs.readFileSync(path.join(dataDir, '同城车站.txt'));
    expect(raw[0]).toBe(0xef);
    expect(raw[1]).toBe(0xbb);
    expect(raw[2]).toBe(0xbf);
    const rows = readLines('同城车站.txt')
      .filter((line) => line.split('\t').length === 3 && line.split('\t')[2].trim() !== '间隔分钟');
    expect(rows.length).toBeGreaterThanOrEqual(620);
    for (const row of rows) {
      const parts = row.split('\t');
      expect(parts.length).toBe(3);
      expect(/^\d+$/.test(parts[2].trim())).toBe(true);
      const minutes = Number(parts[2].trim());
      expect(minutes).toBeGreaterThanOrEqual(15);
      expect(minutes).toBeLessThanOrEqual(110);
    }
  });

  it('12306 表为 5 列 Tab 分隔，分钟数为正整数', () => {
    const raw = fs.readFileSync(path.join(dataDir, '同城换乘时间.txt'));
    expect(raw[0]).toBe(0xef);
    expect(raw[1]).toBe(0xbb);
    expect(raw[2]).toBe(0xbf);
    const rows = readLines('同城换乘时间.txt')
      .filter((line) => line && !line.startsWith('#'));
    expect(rows.length).toBeGreaterThanOrEqual(700);
    for (const row of rows) {
      const parts = row.split('\t');
      expect(parts.length).toBe(5);
      expect(/^\d+$/.test(parts[2].trim())).toBe(true);
      expect(Number(parts[2].trim())).toBeGreaterThan(0);
    }
  });
});
