import { afterEach, describe, expect, it } from 'bun:test';
import { existsSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { SqliteSnapshotStore } from '../../core/src/server/snapshotStore';

const repoRoot = path.resolve(import.meta.dir, '../../..');
const dataDir = path.join(repoRoot, 'data/base');
const dirs: string[] = [];

interface CliResult {
  code: number;
  stdout: string;
  stderr: string;
}

async function cli(args: string[], env: Record<string, string> = {}): Promise<CliResult> {
  const child = Bun.spawn(['bun', 'packages/cli/src/main.ts', ...args], {
    cwd: repoRoot,
    env: { ...process.env, ...env },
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

function snapshotText(serviceDate: string, code: string): string {
  return '离线数据版本：test\n开行日期：' + serviceDate.replace(/-/g, '/') +
    '\n共计1趟\n\n' + code + '\n甲站\t08:00\t08:00\n丙站\t10:00\t10:00\n';
}

function tempDb(): string {
  const dir = mkdtempSync(path.join(tmpdir(), 'yizhuan-cli-db-'));
  dirs.push(dir);
  return path.join(dir, 'snapshots.db');
}

afterEach(() => {
  while (dirs.length > 0) rmSync(dirs.pop() as string, { recursive: true, force: true });
});

describe('yizhuan CLI', () => {
  it('search 输出可解析的 JSON 方案', async () => {
    const result = await cli([
      'search', '北京', '上海', '--no-verify', '--json', '--data-dir', dataDir,
    ], { TRAIN_SNAPSHOT_DB: tempDb() });
    expect(result.code, result.stderr).toBe(0);
    const payload = JSON.parse(result.stdout);
    expect(payload.from).toBe('北京');
    expect(payload.to).toBe('上海');
    expect(payload.verified).toBe(false);
    expect(payload.notice).toContain('未做 12306 停运核验');
    expect(payload.plans.length).toBeGreaterThan(0);
    expect(payload.plans[0].legs[0].train).toBeTruthy();
    expect(payload.plans[0].legs[0].serviceDate).toBeTruthy();
    expect(payload.plans[0].sequence[0].kind).toBe('train');
  }, 120000);

  it('info 报告数据规模', async () => {
    const result = await cli(['info', '--json', '--data-dir', dataDir], {
      TRAIN_SNAPSHOT_DB: tempDb(),
    });
    expect(result.code, result.stderr).toBe(0);
    const payload = JSON.parse(result.stdout);
    expect(payload.stationCount).toBeGreaterThan(1000);
    expect(payload.trainCount).toBeGreaterThan(1000);
  }, 120000);

  it('用法错误退出码为 2 且 JSON 模式下仍可解析', async () => {
    const result = await cli(['search', '北京', '--json']);
    expect(result.code).toBe(2);
    const payload = JSON.parse(result.stdout);
    expect(payload.ok).toBe(false);
    expect(payload.error).toContain('参数个数不对');
  }, 60000);

  it('stops 按车次返回停靠站', async () => {
    const result = await cli(['stops', 'G1', '--json', '--data-dir', dataDir], {
      TRAIN_SNAPSHOT_DB: tempDb(),
    });
    expect(result.code, result.stderr).toBe(0);
    const payload = JSON.parse(result.stdout);
    expect(payload.trains.length).toBeGreaterThan(0);
    expect(payload.trains[0].stops.length).toBeGreaterThan(1);
    expect(payload.trains[0].stops[0].station).toBeTruthy();
  }, 120000);

  it('用仓库种子查询时把快照库写进本机 state', async () => {
    const stateHome = mkdtempSync(path.join(tmpdir(), 'yizhuan-cli-state-'));
    dirs.push(stateHome);
    const result = await cli([
      'search', '北京', '上海', '--no-verify', '--json', '--data-dir', dataDir,
    ], { XDG_STATE_HOME: stateHome, TRAIN_SNAPSHOT_DB: '' });
    expect(result.code, result.stderr).toBe(0);
    expect(existsSync(path.join(stateHome, 'yizhuan/data/snapshots.db'))).toBe(true);
  }, 120000);

  it('--dates 按乘车日分组，不合并不同日期的车次', async () => {
    const dir = mkdtempSync(path.join(tmpdir(), 'yizhuan-cli-dates-'));
    dirs.push(dir);
    writeFileSync(
      path.join(dir, '列车时刻表.txt'),
      '离线数据版本：test\n开行日期：2026/12/07\n共计1趟\n\nG9\n甲站\t07:00\t07:00\n丙站\t09:00\t09:00\n',
      'utf8',
    );
    writeFileSync(path.join(dir, '全国火车站列表.txt'), '甲站\n丙站\n', 'utf8');
    const db = path.join(dir, 'snapshots.db');
    const store = new SqliteSnapshotStore(db);
    await store.write('2026-12-07', snapshotText('2026-12-07', 'G1'));
    await store.write('2026-12-08', snapshotText('2026-12-08', 'G2'));
    store.close();

    const result = await cli([
      'search', '甲站', '丙站',
      '--dates', '2026-12-07,2026-12-08',
      '--max-transfers', '0', '--top', '5',
      '--no-verify', '--json', '--data-dir', dir,
    ]);
    expect(result.code, result.stderr).toBe(0);
    const payload = JSON.parse(result.stdout) as {
      travelDates: string[];
      dates: Array<{
        travelDate: string;
        plans: Array<{ legs: Array<{ train: string; serviceDate: string }> }>;
      }>;
    };
    expect(payload.travelDates).toEqual(['2026-12-07', '2026-12-08']);
    expect(payload.dates).toHaveLength(2);
    expect(payload.dates[0].plans[0].legs[0]).toMatchObject({
      train: 'G1',
      serviceDate: '2026-12-07',
    });
    expect(payload.dates[1].plans[0].legs[0]).toMatchObject({
      train: 'G2',
      serviceDate: '2026-12-08',
    });
  }, 120000);

});
