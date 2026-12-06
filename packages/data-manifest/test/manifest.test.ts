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
  ensureDataManifest,
  generateDataManifest,
  readDataManifest,
  verifyDataManifest,
  writeDataManifest,
} from '../src';

const dirs: string[] = [];

function makeDataDir(): string {
  const dir = mkdtempSync(path.join(tmpdir(), 'yizhuan-manifest-'));
  dirs.push(dir);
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
  return dir;
}

afterEach(() => {
  while (dirs.length > 0) rmSync(dirs.pop() as string, { recursive: true, force: true });
});

describe('数据清单', () => {
  it('按时刻表头和 5 个生成文件计算清单', () => {
    const dir = makeDataDir();
    const manifest = generateDataManifest(dir);
    expect(manifest.dataVersion).toBe('20260101');
    expect(manifest.serviceDate).toBe('2026/01/01');
    expect(manifest.files.map((file) => file.name)).toEqual([
      '列车时刻表.txt',
      '车次双编号.txt',
      '站台信息.txt',
      '全国火车站列表.txt',
      '火车站经纬度.txt',
    ]);
    for (const file of manifest.files) expect(file.sha256).toMatch(/^[0-9a-f]{64}$/);
    expect(manifest.files.find((file) => file.name === '列车时刻表.txt')).toMatchObject({
      source: 'lulutong',
      distribution: 'source-required',
    });
    expect(
      manifest.files.find((file) => file.name === '全国火车站列表.txt'),
    ).toMatchObject({
      source: '12306',
      distribution: 'source-required',
    });
  });

  it('写入后可读且校验通过', () => {
    const dir = makeDataDir();
    writeDataManifest(dir);
    expect(readDataManifest(dir).dataVersion).toBe('20260101');
    expect(verifyDataManifest(dir)).toEqual([]);
  });

  it('清单与时刻表的开行日期允许斜杠和 ISO 两种写法', () => {
    const dir = makeDataDir();
    writeDataManifest(dir);
    const manifest = readDataManifest(dir);
    writeFileSync(
      path.join(dir, '数据清单.json'),
      JSON.stringify({ ...manifest, serviceDate: '2026-01-01' }),
      'utf8',
    );
    expect(verifyDataManifest(dir)).toEqual([]);
  });

  it('文件被改动后报告大小和哈希差异', () => {
    const dir = makeDataDir();
    writeDataManifest(dir);
    appendFileSync(path.join(dir, '站台信息.txt'), 'G1\t上海\t2\r\n', 'utf8');
    const problems = verifyDataManifest(dir);
    expect(problems.some((line) => line.includes('站台信息.txt 大小不一致'))).toBe(true);
    expect(problems.some((line) => line.includes('站台信息.txt SHA-256 不一致'))).toBe(true);
  });

  it('缺少清单时明确报错', () => {
    const dir = makeDataDir();
    expect(() => readDataManifest(dir)).toThrow('缺少 数据清单.json');
    expect(verifyDataManifest(dir).join('')).toContain('缺少 数据清单.json');
  });

  it('缺少清单时按当前数据生成，但不写回数据目录', () => {
    const dir = makeDataDir();
    const ensured = ensureDataManifest(dir);
    expect(ensured.generated).toBe(true);
    expect(ensured.manifest.dataVersion).toBe('20260101');
    expect(JSON.parse(ensured.text).serviceDate).toBe('2026/01/01');
    expect(existsSync(path.join(dir, '数据清单.json'))).toBe(false);
  });

  it('已有清单与数据不一致时拒绝使用', () => {
    const dir = makeDataDir();
    writeDataManifest(dir);
    appendFileSync(path.join(dir, '站台信息.txt'), 'G1\t上海\t2\r\n', 'utf8');
    expect(() => ensureDataManifest(dir)).toThrow('数据清单与数据不一致');
  });

  it('清单是原子写入的合法 JSON', () => {
    const dir = makeDataDir();
    writeDataManifest(dir);
    const text = readFileSync(path.join(dir, '数据清单.json'), 'utf8');
    expect(text.endsWith('\n')).toBe(true);
    expect(JSON.parse(text).schemaVersion).toBe(2);
  });
});
