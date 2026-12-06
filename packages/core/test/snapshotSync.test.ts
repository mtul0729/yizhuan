/** 按需同步：预算上限、TTL 去重、失败退避与已有快照保留。 */
import { afterEach, describe, expect, it } from 'bun:test';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import type { HttpRequest, HttpResponse } from '../src/bridge';
import { SqliteIdentityStore } from '../src/server/identityStore';
import { SqliteServiceStatusStore } from '../src/server/serviceStatusStore';
import { SqliteSnapshotStore } from '../src/server/snapshotStore';
import { SnapshotSynchronizer } from '../src/server/snapshotSync';
import { SnapshotLedger, snapshotWindow } from '../src/server/snapshotLedger';
import type { UpdateOutcome } from '../src/types';
import { emptyUpdateOutcome } from '../src/types';
import { NodeBridge } from './nodeBridge';
import { RunStatus } from '../src/types';

const dirs: string[] = [];

function tempDir(): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'yizhuan-sync-'));
  dirs.push(dir);
  return dir;
}

function timetable(serviceDate: string, codes: string[] = ['G1']): string {
  const lines = [
    '离线数据版本：test',
    '开行日期：' + serviceDate.replace(/-/g, '/'),
    '共计' + codes.length + '趟',
    '',
  ];
  for (const code of codes) {
    lines.push(code, '甲站\t08:00\t08:00', '乙站\t10:00\t10:00', '');
  }
  return lines.join('\n');
}

function success(serviceDate: string, trainCount = 1): UpdateOutcome {
  return {
    ...emptyUpdateOutcome(),
    success: true,
    message: 'ok',
    trainCount,
    stationCount: 2,
    version: 'test',
    serviceDate,
  };
}

function failure(kind: NonNullable<UpdateOutcome['failure']>): UpdateOutcome {
  return {
    ...emptyUpdateOutcome(),
    success: false,
    message: kind,
    failure: kind,
  };
}

afterEach(() => {
  while (dirs.length > 0) fs.rmSync(dirs.pop() as string, { recursive: true, force: true });
});

function makeSync(
  dir: string,
  materialize: (serviceDate: string) => Promise<UpdateOutcome>,
  now: () => number,
): SnapshotSynchronizer {
  return new SnapshotSynchronizer({
    bridge: new NodeBridge(),
    dataDir: dir,
    cacheDir: path.join(dir, 'cache'),
    ledgerPath: path.join(dir, 'snapshots.db'),
    now,
    materialize,
  });
}

class IdentityBridge extends NodeBridge {
  override async http(_request: HttpRequest): Promise<HttpResponse> {
    return {
      ok: true,
      status: 200,
      text: JSON.stringify({
        data: [{ station_train_code: 'G1', train_no: '24000000G10L' }],
      }),
    };
  }

  override async sleep(_ms: number): Promise<void> {
    // 测试不等待限流间隔
  }
}

function be16(value: number): Buffer {
  const buffer = Buffer.alloc(2);
  buffer.writeUInt16BE(value, 0);
  return buffer;
}

function base128(value: number): number[] {
  return [value & 127, (value >> 7) & 127, (value >> 14) & 127, (value >> 21) & 127];
}

function indexFile(names: string[]): Buffer {
  const parts: Buffer[] = [be16(names.length)];
  for (const name of names) {
    const bytes = Buffer.from(name, 'utf8');
    parts.push(be16(bytes.length), bytes);
  }
  return Buffer.concat(parts);
}

/** 一趟 20260101–20261231 有效的 G1：北京 08:00 → 上海 12:00。 */
function oneTrainBucket(): Buffer {
  const payload = Buffer.alloc(15 + 2 * 7);
  base128(20260101).forEach((value, i) => { payload[3 + i] = value; });
  base128(20261231).forEach((value, i) => { payload[7 + i] = value; });
  payload[14] = 2;
  payload[15] = 0; payload[16] = 0; payload[17] = 8; payload[18] = 0; payload[19] = 2;
  payload[22] = 0; payload[23] = 1; payload[24] = 12; payload[25] = 0; payload[26] = 0;
  return Buffer.concat([Buffer.from([0, 0]), payload]);
}

/** 默认更新器路径：返回可解析的路路通数据包，不联网。 */
class UpdateBridge extends NodeBridge {
  constructor() {
    super();
    this.capabilities.canNetwork = false;
    this.lulutongSource = {
      versionUrl: 'http://example.invalid/android.ver',
      dataUrls: ['http://example.invalid/an.db'],
    };
  }

  override async http(_request: HttpRequest): Promise<HttpResponse> {
    return {
      ok: true,
      status: 200,
      text: JSON.stringify({
        version: { data: '20260101', temp: '20260101' },
        dataUrl: ['http://example.invalid/an.db'],
      }),
    };
  }

  override async download(_url: string, dest: string): Promise<void> {
    await this.writeBytes(dest, new Uint8Array([0x50, 0x4b, 0x03, 0x04]));
  }

  override async unzip(_zip: string, dest: string): Promise<void> {
    await this.writeBytes(path.join(dest, 't_i'), indexFile(['G1']));
    await this.writeBytes(path.join(dest, 's_i'), indexFile(['北京', '上海']));
    await this.writeBytes(path.join(dest, 't_rule'), Buffer.from(''));
    await this.writeBytes(path.join(dest, 't0.dat'), oneTrainBucket());
  }
}

describe('snapshotWindow', () => {
  it('覆盖乘车日前两天到到达日上限', () => {
    const window = snapshotWindow('2026-12-05', 2);
    expect(window.start).toBe('2026-12-03');
    expect(window.end).toBe('2026-12-07');
    expect(window.dates).toEqual([
      '2026-12-03', '2026-12-04', '2026-12-05', '2026-12-06', '2026-12-07',
    ]);
  });
});

describe('SnapshotSynchronizer', () => {
  it('一次刷新不超过预算，未跑到的日期标记 remaining', async () => {
    const dir = tempDir();
    const store = new SqliteSnapshotStore(path.join(dir, 'snapshots.db'));
    const calls: string[] = [];
    const sync = makeSync(dir, async (serviceDate) => {
      calls.push(serviceDate);
      await store.write(serviceDate, timetable(serviceDate));
      return success(serviceDate);
    }, () => Date.parse('2026-11-30T00:00:00Z'));

    try {
      const report = await sync.syncWindow('2026-12-05', 2, 2);
      expect(calls.length).toBe(2);
      expect(report.refreshed).toEqual(calls);
      expect(report.failed).toEqual([]);
      expect(report.remaining).toBe(3);
      expect(report.entries.filter((entry) => entry.state === 'fresh').length).toBe(2);
    } finally {
      sync.close();
      store.close();
    }
  });

  it('TTL 内同一窗口不重复刷新', async () => {
    const dir = tempDir();
    const store = new SqliteSnapshotStore(path.join(dir, 'snapshots.db'));
    let calls = 0;
    const sync = makeSync(dir, async (serviceDate) => {
      calls++;
      await store.write(serviceDate, timetable(serviceDate));
      return success(serviceDate);
    }, () => Date.parse('2026-11-30T00:00:00Z'));

    try {
      await sync.syncWindow('2026-12-05', 0, 4);
      expect(calls).toBe(3);
      const again = await sync.syncWindow('2026-12-05', 0, 4);
      expect(calls).toBe(3);
      expect(again.refreshed).toEqual([]);
      expect(again.remaining).toBe(0);
    } finally {
      sync.close();
      store.close();
    }
  });

  it('force 绕过 TTL 重抓整窗，但预算仍然生效', async () => {
    const dir = tempDir();
    const store = new SqliteSnapshotStore(path.join(dir, 'snapshots.db'));
    let calls = 0;
    const sync = makeSync(dir, async (serviceDate) => {
      calls++;
      await store.write(serviceDate, timetable(serviceDate));
      return success(serviceDate);
    }, () => Date.parse('2026-11-30T00:00:00Z'));

    try {
      await sync.syncWindow('2026-12-05', 0, 4);
      expect(calls).toBe(3);

      const forced = await sync.syncWindow('2026-12-05', 0, 2, true);
      expect(calls).toBe(5);
      expect(forced.refreshed).toEqual(['2026-12-05', '2026-12-04']);
      expect(forced.remaining).toBe(1);
      expect(forced.entries.find((entry) => entry.state !== 'fresh')?.state)
        .toBe('stale');
    } finally {
      sync.close();
      store.close();
    }
  });

  it('网络失败写入退避，预算内不再重试', async () => {
    const dir = tempDir();
    let calls = 0;
    const clock = Date.parse('2026-11-30T00:00:00Z');
    const sync = makeSync(dir, async () => {
      calls++;
      return failure('network');
    }, () => clock);

    try {
      const first = await sync.syncWindow('2026-12-05', 0, 3);
      expect(first.failed.length).toBe(3);
      expect(first.failed[0].status).toBe('upstream-error');
      expect(calls).toBe(3);

      const second = await sync.syncWindow('2026-12-05', 0, 3);
      expect(second.refreshed).toEqual([]);
      expect(second.entries.every((entry) => entry.state === 'blocked')).toBe(true);
      expect(calls).toBe(3);

      const inventory = await sync.inventory();
      expect(inventory.jobs.every((job) => job.notBefore > clock)).toBe(true);
    } finally {
      sync.close();
    }
  });

  it('force 绕过失败退避并重新尝试', async () => {
    const dir = tempDir();
    let calls = 0;
    const clock = Date.parse('2026-11-30T00:00:00Z');
    const sync = makeSync(dir, async () => {
      calls++;
      return failure('network');
    }, () => clock);

    try {
      await sync.syncWindow('2026-12-05', 0, 3);
      await sync.syncWindow('2026-12-05', 0, 3);
      expect(calls).toBe(3);

      const forced = await sync.syncWindow('2026-12-05', 0, 3, true);
      expect(calls).toBe(6);
      expect(forced.failed.length).toBe(3);
    } finally {
      sync.close();
    }
  });

  it('force 不抢占正在执行的日期', async () => {
    const dir = tempDir();
    const db = path.join(dir, 'snapshots.db');
    const clock = Date.parse('2026-11-30T00:00:00Z');
    let calls = 0;
    const sync = makeSync(dir, async (serviceDate) => {
      calls++;
      return success(serviceDate);
    }, () => clock);
    const ledger = new SnapshotLedger(db);

    try {
      await sync.enqueue('2026-12-05', 0);
      expect(ledger.claimDue(3, clock).length).toBe(3);

      const forced = await sync.syncWindow('2026-12-05', 0, 4, true);
      expect(calls).toBe(0);
      expect(forced.refreshed).toEqual([]);
      expect(forced.remaining).toBe(3);
      expect(forced.entries.every((entry) => entry.state === 'stale')).toBe(true);
      expect((await sync.inventory()).jobs.every((job) => job.state === 'running'))
        .toBe(true);
    } finally {
      ledger.close();
      sync.close();
    }
  });

  it('失败不删除已有快照', async () => {
    const dir = tempDir();
    const store = new SqliteSnapshotStore(path.join(dir, 'snapshots.db'));
    await store.write('2026-12-05', timetable('2026-12-05', ['G5', 'D6']));
    const sync = makeSync(dir, async () => failure('network'),
      () => Date.parse('2026-11-30T00:00:00Z'));

    try {
      const report = await sync.syncWindow('2026-12-05', 0, 3);
      expect(report.failed.map((item) => item.serviceDate)).toContain('2026-12-05');
      expect(store.has('2026-12-05')).toBe(true);
      expect(store.read('2026-12-05')?.text).toContain('D6');
    } finally {
      sync.close();
      store.close();
    }
  });

  it('区分未到预售期与校验失败', async () => {
    const dir = tempDir();
    const sync = makeSync(dir, async (serviceDate) =>
      serviceDate === '2026-12-05' ? failure('no-service') : failure('validation'),
    () => Date.parse('2026-11-30T00:00:00Z'));

    try {
      const report = await sync.syncWindow('2026-12-05', 0, 3);
      const byDate = new Map(report.failed.map((item) => [item.serviceDate, item.status]));
      expect(byDate.get('2026-12-05')).toBe('not-on-sale');
      expect(byDate.get('2026-12-04')).toBe('invalid');
      const inventory = await sync.inventory();
      expect(inventory.days.find((day) => day.serviceDate === '2026-12-05')?.status)
        .toBe('not-on-sale');
    } finally {
      sync.close();
    }
  });

  it('更新器声称成功但没有快照时按校验失败处理', async () => {
    const dir = tempDir();
    const sync = makeSync(dir, async (serviceDate) => success(serviceDate),
      () => Date.parse('2026-11-30T00:00:00Z'));

    try {
      const report = await sync.syncWindow('2026-12-05', 0, 1);
      expect(report.failed.length).toBe(1);
      expect(report.failed[0].status).toBe('invalid');
      expect(report.failed[0].message).toContain('没有生成日期快照');
    } finally {
      sync.close();
    }
  });

  it('同步完成后为已核验车次补 train_no，受身份预算约束', async () => {
    const dir = tempDir();
    const db = path.join(dir, 'snapshots.db');
    const store = new SqliteSnapshotStore(db);
    const status = new SqliteServiceStatusStore(db);
    const identity = new SqliteIdentityStore(db);
    const bridge = new IdentityBridge();
    bridge.capabilities = { ...bridge.capabilities, canNetwork: true };
    await store.write('2026-12-05', timetable('2026-12-05'));
    await status.write({
      trainCode: 'G1',
      serviceDate: '2026-12-05',
      status: RunStatus.Running,
      checkedAt: 1000,
      source: '12306',
    });
    const sync = new SnapshotSynchronizer({
      bridge,
      dataDir: dir,
      cacheDir: path.join(dir, 'cache'),
      ledgerPath: db,
      identityBudget: 2,
      now: () => Date.parse('2026-11-30T00:00:00Z'),
      materialize: async (serviceDate) => {
        await store.write(serviceDate, timetable(serviceDate));
        return success(serviceDate);
      },
    });
    try {
      const report = await sync.syncWindow('2026-12-05', 0, 1);
      expect(report.identities).toBe(1);
      expect((await identity.readTrain('G1', '2026-12-05'))?.trainNo)
        .toBe('24000000G10L');
      expect((await status.read('G1', '2026-12-05'))?.trainNo)
        .toBe('24000000G10L');
    } finally {
      sync.close();
      identity.close();
      status.close();
      store.close();
    }
  });

  it('默认更新器路径经暂存事务写入快照与账本', async () => {
    const dir = tempDir();
    const dataDir = path.join(dir, 'data');
    const cacheDir = path.join(dir, 'cache');
    const dbPath = path.join(dir, 'snapshots.db');
    fs.mkdirSync(dataDir, { recursive: true });
    const sync = new SnapshotSynchronizer({
      bridge: new UpdateBridge(),
      dataDir,
      cacheDir,
      ledgerPath: dbPath,
      identityBudget: 0,
      now: () => Date.parse('2026-01-01T00:00:00Z'),
    });
    try {
      await sync.enqueue('2026-01-02', 0);
      const report = await sync.run(1);
      expect(report.failed).toEqual([]);
      expect(report.refreshed).toEqual(['2026-01-02']);

      const store = new SqliteSnapshotStore(dbPath);
      try {
        const record = store.read('2026-01-02');
        expect(record?.text).toContain('G1');
        expect(record?.trainCount).toBe(1);
      } finally {
        store.close();
      }
      const inventory = await sync.inventory();
      expect(inventory.days.find((day) => day.serviceDate === '2026-01-02')?.status)
        .toBe('ok');
      expect(inventory.jobs.find((job) => job.serviceDate === '2026-01-02')?.state)
        .toBe('done');
    } finally {
      sync.close();
    }
  });
});
