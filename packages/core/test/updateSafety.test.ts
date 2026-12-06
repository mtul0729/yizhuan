import { describe, expect, it } from 'bun:test';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { NodeBridge } from './nodeBridge';
import { LuLuTongUpdater } from '../src/luLuTong';
import { SqliteSnapshotStore } from '../src/server/snapshotStore';
import type { HttpRequest, HttpResponse } from '../src/bridge';

class FakeBridge extends NodeBridge {
  downloads: string[] = [];
  httpCalls: number = 0;
  failUnzip: boolean = false;
  remoteVersion: string = '20260101';
  archiveFiles: Record<string, Buffer | string> | null = null;

  constructor() {
    super();
    this.capabilities.canNetwork = false; // 避免联网补录，专注更新安全规则
    this.lulutongSource = {
      versionUrl: 'http://example.invalid/android.ver',
      dataUrls: ['http://example.invalid/an.db'],
    };
  }

  async http(_req: HttpRequest): Promise<HttpResponse> {
    this.httpCalls += 1;
    return {
      ok: true,
      status: 200,
      text: JSON.stringify({
        version: { data: this.remoteVersion, temp: '20260101' },
        dataUrl: ['http://example.invalid/an.db'],
      }),
    };
  }

  async download(_url: string, dest: string): Promise<void> {
    this.downloads.push(dest);
    await this.writeBytes(dest, new Uint8Array([0x50, 0x4b, 0x03, 0x04]));
  }

  async unzip(_zip: string, dest: string): Promise<void> {
    if (this.failUnzip) throw new Error('坏包：解压失败');
    if (this.archiveFiles) {
      for (const [name, data] of Object.entries(this.archiveFiles)) {
        await this.writeBytes(path.join(dest, name), typeof data === 'string' ? Buffer.from(data, 'utf8') : data);
      }
      return;
    }
    throw new Error('测试环境未提供解压实现');
  }
}

function be16(value: number): Buffer {
  const b = Buffer.alloc(2);
  b.writeUInt16BE(value, 0);
  return b;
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

/** 造一条 t*.dat 记录（1 趟车、2 站、20260101–20261231 有效）。 */
function oneTrainBucket(): Buffer {
  const payload = Buffer.alloc(15 + 2 * 7);
  base128(20260101).forEach((v, i) => { payload[3 + i] = v; });
  base128(20261231).forEach((v, i) => { payload[7 + i] = v; });
  payload[11] = 0;
  payload[12] = 0;
  payload[13] = 0;
  payload[14] = 2;
  // 北京(0) 08:00/08:02，上海(1) 12:00/12:00
  payload[15] = 0; payload[16] = 0; payload[17] = 8; payload[18] = 0; payload[19] = 2;
  payload[22] = 0; payload[23] = 1; payload[24] = 12; payload[25] = 0; payload[26] = 0;
  return Buffer.concat([Buffer.from([0, 0]), payload]);
}

async function makeEnvironment(remoteVersion: string, localVersion: string, withBucket: boolean, existingTrains: number) {
  const root = path.join(os.tmpdir(), 'yizhuan-update-' + Date.now() + '-' + Math.floor(Math.random() * 100000));
  const dataDir = path.join(root, '初始化文件');
  const cacheRoot = path.join(root, '数据缓存');
  const runtime = path.join(cacheRoot, 'runtime');
  fs.mkdirSync(runtime, { recursive: true });
  fs.mkdirSync(dataDir, { recursive: true });
  fs.writeFileSync(path.join(runtime, 'ver.txt'), localVersion, 'utf8');
  fs.writeFileSync(path.join(runtime, 't_i'), indexFile(['G1']));
  fs.writeFileSync(path.join(runtime, 's_i'), indexFile(['北京', '上海']));
  fs.writeFileSync(path.join(runtime, 't_rule'), '', 'utf8');
  if (withBucket) fs.writeFileSync(path.join(runtime, 't0.dat'), oneTrainBucket());
  const marker = ['原始时刻表未改动'];
  for (let i = 0; i < existingTrains; i++) marker.push('G' + (1000 + i));
  fs.writeFileSync(path.join(dataDir, '列车时刻表.txt'), marker.join('\n'), 'utf8');
  fs.writeFileSync(path.join(dataDir, '全国火车站列表.txt'), '北京\n上海\n', 'utf8');
  fs.writeFileSync(path.join(dataDir, '火车站经纬度.txt'), '北京\t116.40\t39.90\n上海\t121.47\t31.23\n', 'utf8');

  const bridge = new FakeBridge();
  bridge.remoteVersion = remoteVersion;
  return { root, dataDir, cacheRoot, runtime, bridge };
}

describe('一键更新安全规则', () => {
  it('未配置来源时不联网、不下载、不覆盖旧数据', async () => {
    const env = await makeEnvironment('20270101', '20260101', false, 0);
    env.bridge.lulutongSource = undefined;
    const updater = new LuLuTongUpdater(env.bridge, env.dataDir, env.cacheRoot);
    const outcome = await updater.update(new Date(2026, 0, 2), false, false);
    expect(outcome.success).toBe(false);
    expect(outcome.message).toContain('未配置路路通数据源');
    expect(env.bridge.httpCalls).toBe(0);
    expect(env.bridge.downloads.length).toBe(0);
    expect(fs.readFileSync(path.join(env.dataDir, '列车时刻表.txt'), 'utf8')).toContain('原始时刻表未改动');
  });

  it('远端版本不更新时不下载、不覆盖；0 车次放弃写入', async () => {
    const env = await makeEnvironment('20260101', '20261231', false, 0);
    const updater = new LuLuTongUpdater(env.bridge, env.dataDir, env.cacheRoot);
    const outcome = await updater.update(new Date(2026, 0, 2), false, false);
    expect(outcome.success).toBe(false);
    expect(outcome.message).toContain('没有匹配到任何车次');
    expect(env.bridge.downloads.length).toBe(0); // 不降级、不下载
    expect(fs.readFileSync(path.join(env.dataDir, '列车时刻表.txt'), 'utf8')).toContain('原始时刻表未改动');
  });

  it('匹配车次不足现有 1/3 时取消写入', async () => {
    const env = await makeEnvironment('20260101', '20260101', true, 2000);
    const updater = new LuLuTongUpdater(env.bridge, env.dataDir, env.cacheRoot);
    const outcome = await updater.update(new Date(2026, 0, 2), false, false);
    expect(outcome.success).toBe(false);
    expect(outcome.message).toContain('日期可能填错了');
    expect(fs.readFileSync(path.join(env.dataDir, '列车时刻表.txt'), 'utf8')).toContain('原始时刻表未改动');
  });

  it('坏包解压失败时保留旧数据', async () => {
    const env = await makeEnvironment('20270101', '20260101', false, 0);
    env.bridge.failUnzip = true;
    const updater = new LuLuTongUpdater(env.bridge, env.dataDir, env.cacheRoot);
    const outcome = await updater.update(new Date(2026, 0, 2), false, false);
    expect(outcome.success).toBe(false);
    expect(outcome.message).toContain('坏包：解压失败');
    expect(fs.readFileSync(path.join(env.dataDir, '列车时刻表.txt'), 'utf8')).toContain('原始时刻表未改动');
  });

  it('接受路路通新版 t.i / s.i / t.rule 文件名并正常写入', async () => {
    const env = await makeEnvironment('20270101', '20260101', false, 0);
    env.bridge.archiveFiles = {
      'ver.txt': '20270101',
      't.i': indexFile(['G1']),
      's.i': indexFile(['北京', '上海']),
      't.rule': '',
      't0.dat': oneTrainBucket(),
    };
    const updater = new LuLuTongUpdater(env.bridge, env.dataDir, env.cacheRoot);
    const outcome = await updater.update(new Date(2026, 0, 2), false, false);
    expect(outcome.message).toBe('更新完成');
    expect(outcome.success).toBe(true);
    expect(outcome.trainCount).toBe(1);
    expect(fs.readFileSync(path.join(env.dataDir, '列车时刻表.txt'), 'utf8')).toContain('G1');
    expect(fs.existsSync(path.join(env.runtime, 't_i'))).toBe(true);
    expect(fs.existsSync(path.join(env.runtime, 's_i'))).toBe(true);
    expect(fs.existsSync(path.join(env.runtime, 't_rule'))).toBe(true);
  });

  it('snapshot 模式只写日期快照，不改主表', async () => {
    const env = await makeEnvironment('20260101', '20260101', true, 2000);
    const original = fs.readFileSync(path.join(env.dataDir, '列车时刻表.txt'), 'utf8');
    const store = new SqliteSnapshotStore(path.join(env.dataDir, 'snapshots.db'));
    const updater = new LuLuTongUpdater(env.bridge, env.dataDir, env.cacheRoot, undefined, {
      writer: store,
      source: store,
    });
    const outcome = await updater.update(new Date(2026, 0, 2), false, false, undefined, 'snapshot');

    expect(outcome.success).toBe(true);
    expect(outcome.message).toBe('日期快照已更新');
    expect(outcome.snapshotDate).toBe('2026-01-02');
    expect(fs.readFileSync(path.join(env.dataDir, '列车时刻表.txt'), 'utf8')).toBe(original);
    const snapshot = store.read('2026-01-02')?.text || '';
    expect(snapshot).toContain('G1');
    expect(snapshot).toContain('开行日期：2026/01/02');
    expect(fs.existsSync(path.join(env.dataDir, '时刻表-2026-01-02.txt'))).toBe(false);
    expect(fs.existsSync(path.join(env.dataDir, '时刻表索引.txt'))).toBe(false);
    store.close();
  });

  it('snapshot 模式没有快照仓库时明确失败，不回退写文件', async () => {
    const env = await makeEnvironment('20260101', '20260101', true, 2000);
    const updater = new LuLuTongUpdater(env.bridge, env.dataDir, env.cacheRoot);
    const outcome = await updater.update(
      new Date(2026, 0, 2),
      false,
      false,
      undefined,
      'snapshot',
    );

    expect(outcome.success).toBe(false);
    expect(outcome.failure).toBe('validation');
    expect(outcome.message).toContain('SQLite 快照写入器');
    expect(fs.existsSync(path.join(env.dataDir, '时刻表-2026-01-02.txt'))).toBe(false);
  });

  it('all 模式同时写主表与日期快照', async () => {
    const env = await makeEnvironment('20260101', '20260101', true, 0);
    const store = new SqliteSnapshotStore(path.join(env.dataDir, 'snapshots.db'));
    const updater = new LuLuTongUpdater(env.bridge, env.dataDir, env.cacheRoot, undefined, {
      writer: store,
      source: store,
    });
    const outcome = await updater.update(new Date(2026, 0, 2), false, false);

    expect(outcome.success).toBe(true);
    expect(outcome.message).toBe('更新完成');
    expect(outcome.snapshotDate).toBe('2026-01-02');
    expect(fs.readFileSync(path.join(env.dataDir, '列车时刻表.txt'), 'utf8')).toContain('G1');
    expect(store.read('2026-01-02')?.text).toContain('G1');
    store.close();
  });

  it('备份目录最多保留 5 份', async () => {
    const env = await makeEnvironment('20260101', '20261231', false, 0);
    const backupRoot = path.join(env.dataDir, '备份');
    for (let i = 0; i < 8; i++) fs.mkdirSync(path.join(backupRoot, '2026010' + i), { recursive: true });
    await (LuLuTongUpdater as unknown as {
      cleanupBackups(bridge: NodeBridge, root: string): Promise<void>;
    }).cleanupBackups(env.bridge, backupRoot);
    expect(fs.readdirSync(backupRoot).length).toBe(5);
  });
});
