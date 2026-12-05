import { afterEach, describe, expect, it } from 'bun:test';
import {
  appendFileSync,
  existsSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import {
  BUNDLED_DATA_FILES,
  DATA_MANIFEST_FILE,
  parseDataManifest,
} from '@train-transfer/core';
import { verifyDataManifest, writeDataManifest } from '@train-transfer/data-manifest';
import { buildWeb } from '../scripts/build';

const dirs: string[] = [];

function tempDir(label: string): string {
  const dir = mkdtempSync(path.join(tmpdir(), 'train-transfer-' + label + '-'));
  dirs.push(dir);
  return dir;
}

function makeDataDir(withManifest: boolean): string {
  const dir = tempDir('data');
  writeFileSync(
    path.join(dir, '列车时刻表.txt'),
    '\uFEFF离线数据版本：20260101\r\n开行日期：2026/01/01\r\n' +
      '本日，全国列车G有1趟，共计1趟。\r\n\r\nG1\r\n北京南\t06:30\t06:30\r\n上海\t12:00\t12:00\r\n',
    'utf8',
  );
  writeFileSync(path.join(dir, '全国火车站列表.txt'), '北京南\r\n上海\r\n', 'utf8');
  writeFileSync(
    path.join(dir, '火车站经纬度.txt'),
    '北京南\t116.3,39.8\r\n上海\t121.4,31.2\r\n',
    'utf8',
  );
  writeFileSync(path.join(dir, '站台信息.txt'), 'G1\t北京南\t1\r\n', 'utf8');
  writeFileSync(path.join(dir, '车次双编号.txt'), 'G1\tG2\r\n', 'utf8');
  for (const name of BUNDLED_DATA_FILES) {
    const file = path.join(dir, name);
    if (!existsSync(file) && name !== DATA_MANIFEST_FILE) {
      writeFileSync(file, '# 测试数据\n', 'utf8');
    }
  }
  if (withManifest) writeDataManifest(dir);
  return dir;
}

afterEach(() => {
  while (dirs.length > 0) rmSync(dirs.pop() as string, { recursive: true, force: true });
});

describe('Web 构建的数据发布', () => {
  it('缺少清单时构建成功，产物自带与数据一致的清单', async () => {
    const dataDir = makeDataDir(false);
    const outDir = tempDir('dist');
    const result = await buildWeb({
      dataDir,
      outDir,
      minify: false,
      compress: false,
    });

    expect(result.dataManifestGenerated).toBe(true);
    const dataOut = path.join(outDir, 'data');
    expect(existsSync(path.join(dataOut, DATA_MANIFEST_FILE))).toBe(true);
    expect(verifyDataManifest(dataOut)).toEqual([]);
    const manifest = parseDataManifest(
      readFileSync(path.join(dataOut, DATA_MANIFEST_FILE), 'utf8'),
    );
    expect(manifest.dataVersion).toBe('20260101');
    expect(existsSync(path.join(dataOut, '时刻表快照.json'))).toBe(false);
    expect(existsSync(path.join(outDir, 'search.worker.js'))).toBe(false);
    expect(existsSync(path.join(outDir, 'sw.js'))).toBe(false);
    expect(existsSync(path.join(outDir, 'manifest.webmanifest'))).toBe(false);
  });

  it('已有清单与数据不一致时拒绝构建', async () => {
    const dataDir = makeDataDir(true);
    const outDir = tempDir('dist');
    appendFileSync(path.join(dataDir, '站台信息.txt'), 'G1\t上海\t2\r\n', 'utf8');

    await expect(
      buildWeb({ dataDir, outDir, minify: false, compress: false }),
    ).rejects.toThrow('数据清单与数据不一致');
  });

  it('缺少内置数据文件时明确失败，而不是静默跳过', async () => {
    const dataDir = makeDataDir(false);
    const outDir = tempDir('dist');
    rmSync(path.join(dataDir, '同城车站.txt'));

    await expect(
      buildWeb({ dataDir, outDir, minify: false, compress: false }),
    ).rejects.toThrow('缺少内置数据文件：同城车站.txt');
  });
});
