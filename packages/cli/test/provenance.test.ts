/** provenance 命令：来源、优先级、核验时间与内容未变时的去重。 */
import { afterEach, describe, expect, it } from 'bun:test';
import fs from 'node:fs';
import os from 'node:os';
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
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'train-transfer-provenance-cli-'));
  dirs.push(dir);
  fs.writeFileSync(
    path.join(dir, '列车时刻表.txt'),
    '离线数据版本：20260101\n开行日期：2026/01/01\n共计1趟\n\n' +
      'G1\n北京南\t06:30\t06:30\n上海虹桥\t12:00\t12:00\n',
    'utf8',
  );
  fs.writeFileSync(path.join(dir, '全国火车站列表.txt'), '北京南\n上海虹桥\n南京南\n', 'utf8');
  fs.writeFileSync(
    path.join(dir, '火车站经纬度.txt'),
    '北京南\t116.3\t39.8\n上海虹桥\t121.3\t31.2\n',
    'utf8',
  );
  fs.writeFileSync(path.join(dir, '同城车站.txt'), '北京南\t上海虹桥\t45\n', 'utf8');
  fs.writeFileSync(path.join(dir, '手动停靠站.txt'), 'G1\t南京南\t10:00\t10:05\t0\n', 'utf8');
  fs.writeFileSync(path.join(dir, '站台信息.txt'), 'G1\t北京南\t13\n', 'utf8');
  return dir;
}

interface ProvenancePayload {
  total: number;
  summary: Array<{ kind: string; source: string; rows: number }>;
  rows: Array<{
    kind: string;
    key: string;
    source: string;
    sourcePriority: number;
    checkedAt: string;
    detail: string;
  }>;
}

afterEach(() => {
  while (dirs.length > 0) fs.rmSync(dirs.pop() as string, { recursive: true, force: true });
});

describe('provenance 命令', () => {
  it('盘点接驳、手动补站、站台与站点文件来源', async () => {
    const dir = makeDataDir();
    const db = path.join(dir, 'snapshots.db');
    const result = await cli([
      'provenance', '--json', '--all', '--data-dir', dir, '--db', db,
    ]);
    expect(result.code, result.stderr).toBe(0);
    const payload = JSON.parse(result.stdout) as ProvenancePayload;
    expect(payload.total).toBeGreaterThan(5);

    const city = payload.rows.find((row) => row.kind === 'city-link');
    expect(city).toMatchObject({
      source: '同城车站.txt',
      sourcePriority: 300,
      detail: 'minutes=45',
    });
    expect(city?.key).toContain('北京南');
    expect(city?.key).toContain('上海虹桥');

    const manual = payload.rows.find((row) => row.kind === 'manual-stop');
    expect(manual).toMatchObject({
      key: 'G1|南京南',
      source: '手动停靠站.txt',
      sourcePriority: 400,
      detail: 'line=1;arr=10:00;dep=10:05;day=0',
    });

    const platform = payload.rows.find((row) => row.kind === 'platform');
    expect(platform?.detail).toContain('entries=1');
    expect(payload.rows.some((row) => row.kind === 'station' && row.key === '全国火车站列表.txt'))
      .toBe(true);
    expect(payload.rows.some((row) => row.kind === 'station' && row.key === '火车站经纬度.txt'))
      .toBe(true);
    expect(payload.summary.some((row) => row.kind === 'city-link-source' && row.source === '同城车站.txt'))
      .toBe(true);
  }, 120000);

  it('内容未变时重复查询保持首次核验时间', async () => {
    const dir = makeDataDir();
    const db = path.join(dir, 'snapshots.db');
    const args = ['provenance', '--json', '--all', '--data-dir', dir, '--db', db];
    const first = await cli(args);
    expect(first.code, first.stderr).toBe(0);
    const firstPayload = JSON.parse(first.stdout) as ProvenancePayload;
    const firstCity = firstPayload.rows.find((row) => row.kind === 'city-link');
    const firstManual = firstPayload.rows.find((row) => row.kind === 'manual-stop');

    const second = await cli(args);
    expect(second.code, second.stderr).toBe(0);
    const secondPayload = JSON.parse(second.stdout) as ProvenancePayload;
    expect(secondPayload.rows.find((row) => row.kind === 'city-link')?.checkedAt)
      .toBe(firstCity?.checkedAt);
    expect(secondPayload.rows.find((row) => row.kind === 'manual-stop')?.checkedAt)
      .toBe(firstManual?.checkedAt);
  }, 120000);
});
