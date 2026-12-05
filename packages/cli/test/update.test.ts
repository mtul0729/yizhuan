import { afterEach, describe, expect, it } from 'bun:test';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { resolveWritableDataDir } from '../src/data';
import { localIso, parseDate } from '../src/update';

const dirs: string[] = [];

afterEach(() => {
  while (dirs.length > 0) fs.rmSync(dirs.pop() as string, { recursive: true, force: true });
});

function tempDir(): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'train-transfer-update-'));
  dirs.push(dir);
  return dir;
}

describe('更新参数', () => {
  it('日期按本地时区往返', () => {
    const date = parseDate('2026-12-01');
    expect(localIso(date)).toBe('2026-12-01');
    expect(date.getFullYear()).toBe(2026);
    expect(date.getMonth()).toBe(11);
    expect(date.getDate()).toBe(1);
  });

  it('拒绝不存在的日期和错误格式', () => {
    expect(() => parseDate('2026-02-30')).toThrow('日期不合法');
    expect(() => parseDate('2026/12/01')).toThrow('YYYY-MM-DD');
  });

  it('可写目录接受显式目录，并拒绝不存在的目录', () => {
    const dir = tempDir();
    fs.writeFileSync(
      path.join(dir, '列车时刻表.txt'),
      '离线数据版本：20260101\n开行日期：2026/01/01\nG1\n北京南\t06:30\t06:30\n上海\t12:00\t12:00\n',
    );
    expect(resolveWritableDataDir(dir)).toMatchObject({ dir, source: '--data-dir' });
    expect(() => resolveWritableDataDir(path.join(dir, 'missing'))).toThrow('缺少');
  });

  it('本机目录缺失时不会回退到仓库种子', () => {
    const previous = process.env.TRAIN_DATA_DIR;
    process.env.TRAIN_DATA_DIR = path.join(tempDir(), 'missing');
    try {
      expect(() => resolveWritableDataDir()).toThrow('缺少');
    } finally {
      if (previous === undefined) delete process.env.TRAIN_DATA_DIR;
      else process.env.TRAIN_DATA_DIR = previous;
    }
  });
});
