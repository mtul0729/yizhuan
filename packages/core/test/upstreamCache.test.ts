import { afterEach, describe, expect, it } from 'bun:test';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import {
  SNAPSHOTS_SCHEMA_VERSION,
  SqliteJsonCache,
  openSnapshotsDb,
} from '../src/server';

const dirs: string[] = [];

function tempDb(): string {
  const dir = mkdtempSync(path.join(tmpdir(), 'train-transfer-upstream-cache-'));
  dirs.push(dir);
  return path.join(dir, 'snapshots.db');
}

afterEach(() => {
  while (dirs.length > 0) rmSync(dirs.pop() as string, { recursive: true, force: true });
});

describe('上游增强持久缓存', () => {
  it('按 namespace + key 保存 JSON，并随 TTL 过期', () => {
    let now = 1_000;
    const cache = new SqliteJsonCache(tempDb(), { now: () => now });
    cache.set('online-result', 'G531', { ok: true, items: [1] }, 5_000);

    expect(cache.get('online-result', 'G531')).toEqual({ ok: true, items: [1] });
    expect(cache.get('online-result', 'G1')).toBeNull();
    expect(cache.get('online-price', 'G531')).toBeNull();

    now += 5_001;
    expect(cache.get('online-result', 'G531')).toBeNull();
    cache.close();
  });

  it('同名 key 覆盖写入，prune 只删过期行', () => {
    let now = 10_000;
    const cache = new SqliteJsonCache(tempDb(), { now: () => now });
    cache.set('online-price', 'a', 1, 1_000);
    cache.set('online-price', 'a', 2, 1_000);
    cache.set('online-price', 'b', 3, 60_000);

    expect(cache.get('online-price', 'a')).toBe(2);
    now += 2_000;
    expect(cache.prune()).toBe(1);
    expect(cache.get('online-price', 'a')).toBeNull();
    expect(cache.get('online-price', 'b')).toBe(3);
    cache.close();
  });

  it('打开数据库时升级到当前 schema', () => {
    const file = tempDb();
    const db = openSnapshotsDb(file);
    const row = db.query('PRAGMA user_version').get() as { user_version: number };
    expect(Number(row.user_version)).toBe(SNAPSHOTS_SCHEMA_VERSION);
    expect(SNAPSHOTS_SCHEMA_VERSION).toBe(11);
    db.close();
  });
});
