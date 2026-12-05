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
  const dir = mkdtempSync(path.join(tmpdir(), 'train-transfer-cli-db-'));
  dirs.push(dir);
  return path.join(dir, 'snapshots.db');
}

afterEach(() => {
  while (dirs.length > 0) rmSync(dirs.pop() as string, { recursive: true, force: true });
});

describe('train-transfer CLI', () => {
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
    const stateHome = mkdtempSync(path.join(tmpdir(), 'train-transfer-cli-state-'));
    dirs.push(stateHome);
    const result = await cli([
      'search', '北京', '上海', '--no-verify', '--json', '--data-dir', dataDir,
    ], { XDG_STATE_HOME: stateHome, TRAIN_SNAPSHOT_DB: '' });
    expect(result.code, result.stderr).toBe(0);
    expect(existsSync(path.join(stateHome, 'train-transfer/data/snapshots.db'))).toBe(true);
  }, 120000);

  it('--dates 按乘车日分组，不合并不同日期的车次', async () => {
    const dir = mkdtempSync(path.join(tmpdir(), 'train-transfer-cli-dates-'));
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

  it('跨 CLI 进程复用缓存目录里的规划候选池', async () => {
    const dir = mkdtempSync(path.join(tmpdir(), 'train-transfer-cli-cache-'));
    dirs.push(dir);
    writeFileSync(
      path.join(dir, '列车时刻表.txt'),
      '离线数据版本：test\n开行日期：2026/12/07\n共计1趟\n\nG9\n甲站\t07:00\t07:00\n丙站\t09:00\t09:00\n',
      'utf8',
    );
    writeFileSync(path.join(dir, '全国火车站列表.txt'), '甲站\n丙站\n', 'utf8');
    const env = { TRAIN_PLANNER_CACHE_DB: path.join(dir, 'planner-cache.db') };
    const args = [
      'search', '甲站', '丙站',
      '--max-transfers', '0', '--no-verify', '--no-discover',
      '--json', '--verbose', '--data-dir', dir,
    ];

    const cold = await cli(args, env);
    expect(cold.code, cold.stderr).toBe(0);
    expect(cold.stderr).toContain('持久层 0 命中 / 1 未命中');

    const warm = await cli(args, env);
    expect(warm.code, warm.stderr).toBe(0);
    expect(warm.stderr).toContain('持久层 1 命中 / 0 未命中');
  }, 120000);

  it('跨 CLI 进程复用同一出发站的轮次前沿', async () => {
    const dir = mkdtempSync(path.join(tmpdir(), 'train-transfer-cli-frontier-'));
    dirs.push(dir);
    writeFileSync(
      path.join(dir, '列车时刻表.txt'),
      '离线数据版本：test\n开行日期：2026/12/07\n共计2趟\n\n' +
        'G1\n甲站\t07:00\t07:00\n乙站\t08:00\t08:00\n\n' +
        'G2\n甲站\t09:00\t09:00\n丙站\t11:00\t11:00\n',
      'utf8',
    );
    writeFileSync(path.join(dir, '全国火车站列表.txt'), '甲站\n乙站\n丙站\n', 'utf8');
    const env = { TRAIN_PLANNER_CACHE_DB: path.join(dir, 'planner-cache.db') };
    const common = [
      '--max-transfers', '0', '--no-verify', '--no-discover',
      '--json', '--verbose', '--data-dir', dir,
    ];

    const cold = await cli(['search', '甲站', '乙站', ...common], env);
    expect(cold.code, cold.stderr).toBe(0);

    const warm = await cli(['search', '甲站', '丙站', ...common], env);
    expect(warm.code, warm.stderr).toBe(0);
    expect(warm.stderr).toContain('前沿持久层 1 命中 / 0 未命中');
    const payload = JSON.parse(warm.stdout) as {
      plans: Array<{ legs: Array<{ train: string }> }>;
    };
    expect(payload.plans[0].legs[0].train).toBe('G2');
  }, 120000);
});
