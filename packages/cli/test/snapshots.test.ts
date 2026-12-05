import { afterEach, describe, expect, it } from 'bun:test';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { RunStatus } from '../../core/src/types';
import { SqliteServiceStatusStore } from '../../core/src/server/serviceStatusStore';
import { SqliteSnapshotStore } from '../../core/src/server/snapshotStore';
import { SqliteDiscoveryStatsStore } from '../../core/src/server/discoveryStatsStore';
import { repoDataDir, snapshotDbPath } from '../src/data';

const repoRoot = path.resolve(import.meta.dir, '../../..');
const dirs: string[] = [];

interface CliResult {
  code: number;
  stdout: string;
  stderr: string;
}

async function cli(args: string[], env?: Record<string, string>): Promise<CliResult> {
  const child = Bun.spawn(['bun', 'packages/cli/src/main.ts', ...args], {
    cwd: repoRoot,
    env: env ? { ...process.env, ...env } : process.env,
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
  const dir = mkdtempSync(path.join(tmpdir(), 'yizhuan-cli-snapshots-'));
  dirs.push(dir);
  writeFileSync(
    path.join(dir, '列车时刻表.txt'),
    '\uFEFF离线数据版本：20260101\r\n开行日期：2026/01/01\r\n共计1趟\r\n\r\n' +
      'G1\r\n北京南\t06:30\t06:30\r\n上海\t12:00\t12:00\r\n',
    'utf8',
  );
  writeFileSync(path.join(dir, '全国火车站列表.txt'), '北京南\n上海\n', 'utf8');
  writeFileSync(path.join(dir, '火车站经纬度.txt'), '北京南\t116.3\t39.8\n上海\t121.4\t31.2\n', 'utf8');
  return dir;
}

function snapshotText(serviceDate: string): string {
  return '离线数据版本：test\n开行日期：' + serviceDate.replace(/-/g, '/') +
    '\n共计1趟\n\nG1\n北京南\t06:30\t06:30\n上海\t12:00\t12:00\n';
}

async function writeDb(dir: string, dates: string[]): Promise<string> {
  const dbPath = path.join(dir, 'snapshots.db');
  const store = new SqliteSnapshotStore(dbPath);
  try {
    for (const date of dates) await store.write(date, snapshotText(date));
  } finally {
    store.close();
  }
  return dbPath;
}

async function listDb(dbPath: string): Promise<string[]> {
  const store = new SqliteSnapshotStore(dbPath);
  try {
    return store.list().map((entry) => entry.serviceDate);
  } finally {
    store.close();
  }
}

afterEach(() => {
  while (dirs.length > 0) rmSync(dirs.pop() as string, { recursive: true, force: true });
});

describe('snapshots 命令', () => {
  it('空数据目录列出 0 份快照', async () => {
    const dir = makeDataDir();
    const db = path.join(dir, 'snapshots.db');
    const result = await cli([
      'snapshots', 'list', '--json', '--data-dir', dir, '--db', db,
    ]);
    expect(result.code, result.stderr).toBe(0);
    const payload = JSON.parse(result.stdout) as {
      count: number;
      db: string;
      snapshots: unknown[];
    };
    expect(payload.count).toBe(0);
    expect(payload.snapshots).toEqual([]);
    expect(payload.db).toBe(db);
    expect(payload.db.endsWith('snapshots.db')).toBe(true);
  }, 120000);

  it('不带子命令默认盘点', async () => {
    const dir = makeDataDir();
    const result = await cli([
      'snapshots', '--json', '--data-dir', dir, '--db', path.join(dir, 'snapshots.db'),
    ]);
    expect(result.code, result.stderr).toBe(0);
    expect(JSON.parse(result.stdout).count).toBe(0);
  }, 120000);

  it('prewarm 单次预建按预算入队，不联网也能给出窗口', async () => {
    const dir = makeDataDir();
    const result = await cli([
      'snapshots', 'prewarm', '--date', '2026-12-05', '--days', '2', '--budget', '0',
      '--json', '--data-dir', dir, '--db', path.join(dir, 'snapshots.db'),
    ]);
    expect(result.code, result.stderr).toBe(0);
    const payload = JSON.parse(result.stdout) as {
      travelDate: string;
      refreshed: string[];
      remaining: number;
      entries: Array<{ serviceDate: string; state: string }>;
    };
    expect(payload.travelDate).toBe('2026-12-05');
    expect(payload.refreshed).toEqual([]);
    expect(payload.remaining).toBeGreaterThan(0);
    expect(payload.entries.map((entry) => entry.serviceDate)).toContain('2026-12-05');
    expect(payload.entries.every((entry) => entry.state !== 'fresh')).toBe(true);
  }, 120000);

  it('prune 删除保留窗口之外的快照', async () => {
    const dir = makeDataDir();
    const db = await writeDb(dir, ['2020-01-01', '2026-12-05']);
    const result = await cli([
      'snapshots', 'prune', '--date', '2026-12-05',
      '--keep-past', '1', '--keep-future', '2',
      '--json', '--data-dir', dir, '--db', db,
    ]);
    expect(result.code, result.stderr).toBe(0);
    const payload = JSON.parse(result.stdout) as {
      keepFrom: string;
      keepTo: string;
      removed: string[];
    };
    expect(payload.keepFrom).toBe('2026-12-04');
    expect(payload.keepTo).toBe('2026-12-07');
    expect(payload.removed).toEqual(['2020-01-01']);
    expect(await listDb(db)).toEqual(['2026-12-05']);
  }, 120000);

  it('prune 默认只清理过去，未来快照全部保留', async () => {
    const dir = makeDataDir();
    const db = await writeDb(dir, ['2020-01-01', '2026-12-05', '2027-06-01']);
    const result = await cli([
      'snapshots', 'prune', '--date', '2026-12-05', '--keep-past', '1',
      '--json', '--data-dir', dir, '--db', db,
    ]);
    expect(result.code, result.stderr).toBe(0);
    const payload = JSON.parse(result.stdout) as {
      keepFrom: string;
      keepTo: string;
      removed: string[];
    };
    expect(payload.keepFrom).toBe('2026-12-04');
    expect(payload.keepTo).toBe('9999-12-31');
    expect(payload.removed).toEqual(['2020-01-01']);
    expect(await listDb(db)).toEqual(['2026-12-05', '2027-06-01']);
  }, 120000);

  it('prune 至少保留最新一份快照，即使它远早于保留窗口', async () => {
    const dir = makeDataDir();
    const db = await writeDb(dir, ['2020-01-01']);
    const result = await cli([
      'snapshots', 'prune', '--date', '2026-12-05',
      '--json', '--data-dir', dir, '--db', db,
    ]);
    expect(result.code, result.stderr).toBe(0);
    const payload = JSON.parse(result.stdout) as { removed: string[] };
    expect(payload.removed).toEqual([]);
    expect(await listDb(db)).toEqual(['2020-01-01']);
  }, 120000);

  it('budget=0 只盘点入队，不联网也不生成快照', async () => {
    const dir = makeDataDir();
    const result = await cli([
      'snapshots', 'sync', '--date', '2026-12-05', '--days', '0', '--budget', '0',
      '--json', '--data-dir', dir, '--db', path.join(dir, 'snapshots.db'),
    ]);
    expect(result.code, result.stderr).toBe(0);
    const payload = JSON.parse(result.stdout) as {
      budget: number;
      refreshed: string[];
      failed: unknown[];
      skipped: string[];
      remaining: number;
      entries: Array<{ serviceDate: string; state: string }>;
    };
    expect(payload.budget).toBe(0);
    expect(payload.refreshed).toEqual([]);
    expect(payload.failed).toEqual([]);
    expect(payload.skipped).toContain('budget=0');
    expect(payload.remaining).toBe(3);
    expect(payload.entries.map((entry) => entry.serviceDate))
      .toEqual(['2026-12-03', '2026-12-04', '2026-12-05']);
    expect(payload.entries.every((entry) => entry.state === 'missing')).toBe(true);
  }, 120000);

  it('sync --force 在 budget=0 时仍把整窗置为待刷新', async () => {
    const dir = makeDataDir();
    const result = await cli([
      'snapshots', 'sync', '--date', '2026-12-05', '--days', '0', '--budget', '0',
      '--force', '--json', '--data-dir', dir, '--db', path.join(dir, 'snapshots.db'),
    ]);
    expect(result.code, result.stderr).toBe(0);
    const payload = JSON.parse(result.stdout) as {
      skipped: string[];
      remaining: number;
      entries: Array<{ state: string }>;
    };
    expect(payload.skipped).toContain('budget=0');
    expect(payload.remaining).toBe(3);
    expect(payload.entries.every((entry) => entry.state === 'stale')).toBe(true);
  }, 120000);

  it('sync 缺少 --date 返回用法错误', async () => {
    const dir = makeDataDir();
    const result = await cli([
      'snapshots', 'sync', '--json', '--data-dir', dir, '--db', path.join(dir, 'snapshots.db'),
    ]);
    expect(result.code).toBe(2);
    expect(JSON.parse(result.stdout).error).toContain('--date');
  }, 120000);

  it('identity budget=0 只盘点已核验车次，不联网', async () => {
    const dir = makeDataDir();
    const db = await writeDb(dir, ['2026-12-07']);
    const status = new SqliteServiceStatusStore(db);
    try {
      await status.write({
        trainCode: 'G1',
        serviceDate: '2026-12-07',
        status: RunStatus.Running,
        checkedAt: 1000,
        source: '12306',
      });
    } finally {
      status.close();
    }
    const result = await cli([
      'snapshots', 'identity', '--date', '2026-12-07', '--budget', '0',
      '--json', '--data-dir', dir, '--db', db,
    ]);
    expect(result.code, result.stderr).toBe(0);
    const payload = JSON.parse(result.stdout) as {
      verifiedTrains: number;
      identifiedBefore: number;
      found: number;
      identifiedAfter: number;
      missing: number;
    };
    expect(payload.verifiedTrains).toBe(1);
    expect(payload.identifiedBefore).toBe(0);
    expect(payload.found).toBe(0);
    expect(payload.identifiedAfter).toBe(0);
    expect(payload.missing).toBe(1);
  }, 120000);

  it('写操作不会回退到仓库种子数据', async () => {
    const missing = path.join(makeDataDir(), 'missing');
    const commands = [
      ['snapshots', 'sync', '--date', '2026-12-05'],
      ['snapshots', 'prewarm', '--date', '2026-12-05'],
      ['snapshots', 'identity', '--date', '2026-12-05'],
      ['snapshots', 'prune', '--date', '2026-12-05'],
      ['snapshots', 'train', 'G1', '--date', '2026-12-05'],
    ];
    for (const args of commands) {
      const result = await cli(args, { TRAIN_DATA_DIR: missing });
      expect(result.code, args.join(' ')).toBe(1);
      expect(result.stderr).toContain('TRAIN_DATA_DIR');
      expect(result.stderr).toContain('缺少');
    }
  }, 120000);

  it('仓库种子目录默认把快照库放到本机 state', () => {
    const stateHome = makeDataDir();
    const previousState = process.env.XDG_STATE_HOME;
    const previousDb = process.env.TRAIN_SNAPSHOT_DB;
    delete process.env.TRAIN_SNAPSHOT_DB;
    process.env.XDG_STATE_HOME = stateHome;
    try {
      expect(snapshotDbPath(repoDataDir())).toBe(
        path.join(stateHome, 'yizhuan/data/snapshots.db'),
      );
      const dir = makeDataDir();
      expect(snapshotDbPath(dir)).toBe(path.join(dir, 'snapshots.db'));
      expect(snapshotDbPath(repoDataDir(), path.join(dir, 'custom.db')))
        .toBe(path.join(dir, 'custom.db'));
    } finally {
      if (previousState === undefined) delete process.env.XDG_STATE_HOME;
      else process.env.XDG_STATE_HOME = previousState;
      if (previousDb === undefined) delete process.env.TRAIN_SNAPSHOT_DB;
      else process.env.TRAIN_SNAPSHOT_DB = previousDb;
    }
  });

  it('station 按日期区间返回某站发车', async () => {
    const dir = makeDataDir();
    const db = await writeDb(dir, ['2026-12-07', '2026-12-08']);
    const result = await cli([
      'snapshots', 'station', '北京南站',
      '--from', '2026-12-07', '--to', '2026-12-08',
      '--json', '--data-dir', dir, '--db', db,
    ]);
    expect(result.code, result.stderr).toBe(0);
    const payload = JSON.parse(result.stdout) as {
      station: string;
      dates: string[];
      count: number;
      departures: Array<{ serviceDate: string; stationName: string; depMin: number }>;
    };
    expect(payload.station).toBe('北京南站');
    expect(payload.dates).toEqual(['2026-12-07', '2026-12-08']);
    expect(payload.count).toBe(2);
    expect(payload.departures.map((row) => [row.serviceDate, row.stationName, row.depMin]))
      .toEqual([
        ['2026-12-07', '北京南', 6 * 60 + 30],
        ['2026-12-08', '北京南', 6 * 60 + 30],
      ]);
  }, 120000);

  it('status 按预算盘点站级发车，0 预算不联网', async () => {
    const dir = makeDataDir();
    const db = await writeDb(dir, ['2026-12-07']);
    const result = await cli([
      'snapshots', 'status', '--date', '2026-12-07', '--station', '北京南站',
      '--budget', '0', '--json', '--data-dir', dir, '--db', db,
    ]);
    expect(result.code, result.stderr).toBe(0);
    const payload = JSON.parse(result.stdout) as {
      station: string;
      departures: number;
      checked: number;
      remaining: number;
      trains: unknown[];
    };
    expect(payload.station).toBe('北京南站');
    expect(payload.departures).toBe(1);
    expect(payload.checked).toBe(0);
    expect(payload.remaining).toBe(1);
    expect(payload.trains).toEqual([]);
  }, 120000);

  it('status --force 忽略缓存状态', async () => {
    const dir = makeDataDir();
    const db = await writeDb(dir, ['2026-12-07']);
    const status = new SqliteServiceStatusStore(db);
    try {
      await status.write({
        trainCode: 'G1',
        serviceDate: '2026-12-07',
        status: RunStatus.Running,
        checkedAt: Date.now(),
        source: '12306',
        sourcePriority: 100,
      });
    } finally {
      status.close();
    }
    const cached = await cli([
      'snapshots', 'status', '--date', '2026-12-07', '--station', '北京南站',
      '--budget', '0', '--json', '--data-dir', dir, '--db', db,
    ]);
    expect(cached.code, cached.stderr).toBe(0);
    expect(JSON.parse(cached.stdout).remaining).toBe(0);
    const forced = await cli([
      'snapshots', 'status', '--date', '2026-12-07', '--station', '北京南站',
      '--force', '--budget', '0', '--json', '--data-dir', dir, '--db', db,
    ]);
    expect(forced.code, forced.stderr).toBe(0);
    expect(JSON.parse(forced.stdout).remaining).toBe(1);
  }, 120000);

  it('status 缺少日期或车站返回用法错误', async () => {
    const dir = makeDataDir();
    const db = path.join(dir, 'snapshots.db');
    const noDate = await cli([
      'snapshots', 'status', '--station', '北京南站',
      '--data-dir', dir, '--db', db,
    ]);
    expect(noDate.code).toBe(2);
    expect(noDate.stderr).toContain('--date');
    const noStation = await cli([
      'snapshots', 'status', '--date', '2026-12-07',
      '--data-dir', dir, '--db', db,
    ]);
    expect(noStation.code).toBe(2);
    expect(noStation.stderr).toContain('--station');
  }, 120000);

  it('discovery-stats 汇总补全产出与换乘重查效果', async () => {
    const dir = makeDataDir();
    const db = path.join(dir, 'snapshots.db');
    const stats = new SqliteDiscoveryStatsStore(db);
    try {
      stats.record({
        serviceDate: '2026-12-07',
        fromStation: '北京南',
        toStation: '上海',
        source: '12306-station-board',
        cached: false,
        queried: 2,
        candidates: 3,
        missing: 2,
        attempted: 2,
        created: 1,
        updated: 1,
        unchanged: 0,
        skipped: 3,
        skipNoTrainNo: 1,
        skipNotInSequence: 1,
        failed: 0,
        requestFailed: false,
        budgetSkipped: 0,
        remaining: 0,
        at: '2026-12-01T10:00:00.000Z',
      });
      stats.recordPlanEffect({
        serviceDate: '2026-12-07',
        fromStation: '北京南',
        toStation: '上海',
        plansBefore: 4,
        plansAfter: 5,
        at: '2026-12-01T10:01:00.000Z',
      });
    } finally {
      stats.close();
    }

    const result = await cli([
      'snapshots', 'discovery-stats',
      '--from', '2026-12-07', '--to', '2026-12-07', '--station', '北京南',
      '--json', '--data-dir', dir, '--db', db,
    ]);
    expect(result.code, result.stderr).toBe(0);
    const payload = JSON.parse(result.stdout) as {
      count: number;
      summary: {
        runs: number;
        attempted: number;
        created: number;
        updated: number;
        skipped: number;
        skipNoTrainNo: number;
        skipNotInSequence: number;
        unattributedSkips: number;
        writeRate: number;
      };
      rows: Array<{ fromStation: string; toStation: string }>;
      planEffect: {
        runs: number;
        plansBefore: number;
        plansAfter: number;
        plansAdded: number;
      };
    };
    expect(payload.count).toBe(1);
    expect(payload.summary).toMatchObject({
      runs: 1,
      attempted: 2,
      created: 1,
      updated: 1,
      skipped: 3,
      skipNoTrainNo: 1,
      skipNotInSequence: 1,
      unattributedSkips: 1,
      writeRate: 1,
    });
    expect(payload.rows[0]).toMatchObject({ fromStation: '北京南', toStation: '上海' });
    expect(payload.planEffect).toMatchObject({
      runs: 1,
      plansBefore: 4,
      plansAfter: 5,
      plansAdded: 1,
    });
  }, 120000);
});
