import { afterEach, describe, expect, it } from 'bun:test';
import { appendFileSync, existsSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';

const repoRoot = path.resolve(import.meta.dir, '../../..');
const dirs: string[] = [];

interface CliResult {
  code: number;
  stdout: string;
  stderr: string;
}

async function cli(args: string[]): Promise<CliResult> {
  const child = Bun.spawn(['bun', 'packages/cli/src/main.ts', ...args], {
    cwd: repoRoot,
    stdout: 'pipe',
    stderr: 'pipe',
  });
  const [stdout, stderr, code] = await Promise.all([
    new Response(child.stdout).text(),
    new Response(child.stderr).text(),
    child.exited,
  ]);
  return { code, stdout, stderr };
}

function makeDataDir(): string {
  const dir = mkdtempSync(path.join(tmpdir(), 'train-transfer-check-'));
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

describe('data-check', () => {
  it('缺少清单时通过但给出警告', async () => {
    const dir = makeDataDir();
    const result = await cli(['data-check', '--json', '--data-dir', dir]);
    expect(result.code, result.stderr).toBe(0);
    const payload = JSON.parse(result.stdout);
    expect(payload.ok).toBe(true);
    expect(payload.manifest).toBe('missing');
    expect(payload.warnings.join('')).toContain('数据清单.json');
  }, 120000);

  it('--strict 把清单缺失当作失败', async () => {
    const dir = makeDataDir();
    const result = await cli(['data-check', '--json', '--strict', '--data-dir', dir]);
    expect(result.code).toBe(1);
    const payload = JSON.parse(result.stdout);
    expect(payload.ok).toBe(false);
    expect(payload.manifest).toBe('missing');
  }, 120000);

  it('--write-manifest 生成清单后可正常校验', async () => {
    const dir = makeDataDir();
    const written = await cli(['data-check', '--json', '--write-manifest', '--data-dir', dir]);
    expect(written.code, written.stderr).toBe(0);
    expect(JSON.parse(written.stdout).manifest).toBe('ok');
    expect(existsSync(path.join(dir, '数据清单.json'))).toBe(true);

    const checked = await cli(['data-check', '--json', '--data-dir', dir]);
    expect(checked.code, checked.stderr).toBe(0);
    expect(JSON.parse(checked.stdout).manifest).toBe('ok');
  }, 120000);

  it('文件被改动后返回非零并报告哈希差异', async () => {
    const dir = makeDataDir();
    await cli(['data-check', '--write-manifest', '--data-dir', dir]);
    appendFileSync(path.join(dir, '站台信息.txt'), 'G1\t上海\t2\r\n', 'utf8');
    const result = await cli(['data-check', '--json', '--data-dir', dir]);
    expect(result.code).toBe(1);
    const payload = JSON.parse(result.stdout);
    expect(payload.ok).toBe(false);
    expect(payload.manifest).toBe('invalid');
    expect(payload.problems.join('')).toContain('SHA-256');
  }, 120000);
});
