import { describe, expect, it } from 'bun:test';
import { existsSync } from 'node:fs';
import path from 'node:path';
import {
  BUNDLED_DATA_FILES,
  DATA_FILES,
  DATA_MANIFEST_FILE,
  MANIFEST_DATA_FILES,
  PUBLIC_DATA_FILES,
  SEED_SYNC_DATA_FILES,
  SOURCE_REQUIRED_DATA_FILES,
  UPDATE_REQUIRED_DATA_FILES,
  USER_EDITABLE_DATA_FILES,
  dataFileSpec,
} from '../src';

describe('数据文件清单', () => {
  it('文件名唯一，清单覆盖全部角色', () => {
    const names = DATA_FILES.map((file) => file.name);
    expect(new Set(names).size).toBe(names.length);
    for (const name of BUNDLED_DATA_FILES) expect(names).toContain(name);
    expect(BUNDLED_DATA_FILES).toContain(DATA_MANIFEST_FILE);
    expect(MANIFEST_DATA_FILES).toEqual([
      '列车时刻表.txt',
      '车次双编号.txt',
      '站台信息.txt',
      '火车站经纬度.txt',
    ]);
    expect(USER_EDITABLE_DATA_FILES).toEqual(['普速卧铺规则.txt', '手动停靠站.txt']);
    expect(SEED_SYNC_DATA_FILES).toEqual([
      '车站补充.txt',
      '车站排除.txt',
      '同城车站-公开知识.txt',
      '假同城车站.txt',
    ]);
  });

  it('每个文件都有来源与分发边界', () => {
    for (const file of DATA_FILES) {
      expect(file.source).not.toBe('');
      expect(['public', 'source-required']).toContain(file.distribution);
    }
    expect(PUBLIC_DATA_FILES).toEqual([
      '车站补充.txt',
      '车站排除.txt',
      '同城车站-公开知识.txt',
      '假同城车站.txt',
      '普速卧铺规则.txt',
      '手动停靠站.txt',
      DATA_MANIFEST_FILE,
    ]);
    expect(SOURCE_REQUIRED_DATA_FILES).toEqual([
      '列车时刻表.txt',
      '车次双编号.txt',
      '站台信息.txt',
      '火车站经纬度.txt',
      '同城车站.txt',
      '同城换乘时间.txt',
    ]);
  });

  it('公开知识子集可公开，完整同城表依赖用户数据源', () => {
    const publicKnowledge = dataFileSpec('同城车站-公开知识.txt');
    expect(publicKnowledge?.source).toBe('public-knowledge');
    expect(publicKnowledge?.distribution).toBe('public');

    const fullTable = dataFileSpec('同城车站.txt');
    expect(fullTable?.source).toBe('computed');
    expect(fullTable?.distribution).toBe('source-required');
  });

  it('更新必需文件等于生成文件加清单自身', () => {
    expect(UPDATE_REQUIRED_DATA_FILES).toEqual([
      ...MANIFEST_DATA_FILES,
      DATA_MANIFEST_FILE,
    ]);
  });

  it('用户可编辑文件与更新生成文件都随构建发布', () => {
    for (const name of [...USER_EDITABLE_DATA_FILES, ...MANIFEST_DATA_FILES]) {
      expect(BUNDLED_DATA_FILES).toContain(name);
    }
  });

  const dataDir = path.resolve(import.meta.dir, '../../../data/base');
  const hasData = existsSync(path.join(dataDir, '列车时刻表.txt'));
  it.skipIf(!hasData)('生成文件在基础数据目录中齐全', () => {
    for (const name of MANIFEST_DATA_FILES) {
      expect(existsSync(path.join(dataDir, name))).toBe(true);
    }
  });
});
