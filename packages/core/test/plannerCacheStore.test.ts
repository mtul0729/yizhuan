/** 规划缓存独立落在 cache 目录，不混入 snapshots.db。 */
import { afterEach, describe, expect, it } from 'bun:test';
import { existsSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { SqlitePlannerCache } from '../src/server';

const dirs: string[] = [];

function tempFile(): string {
  const dir = mkdtempSync(path.join(tmpdir(), 'train-transfer-planner-cache-'));
  dirs.push(dir);
  return path.join(dir, 'planner-cache.db');
}

afterEach(() => {
  while (dirs.length > 0) rmSync(dirs.pop() as string, { recursive: true, force: true });
});

describe('规划缓存文件', () => {
  it('按数据作用域保存字符串，并能在新实例中恢复', () => {
    const file = tempFile();
    const cache = new SqlitePlannerCache(file);
    cache.set('data-a', 'plan-a', '{"ok":true}');
    cache.close();

    expect(existsSync(file)).toBe(true);
    const reopened = new SqlitePlannerCache(file);
    expect(reopened.get('data-a', 'plan-a')).toBe('{"ok":true}');
    expect(reopened.get('data-b', 'plan-a')).toBeNull();
    expect(reopened.get('data-a', 'plan-b')).toBeNull();
    reopened.close();
  });

  it('按 TTL 过期并清理', () => {
    let now = 1_000;
    const cache = new SqlitePlannerCache(tempFile(), {
      now: () => now,
      ttlMs: 5_000,
    });
    cache.set('data', 'plan', 'value');
    expect(cache.get('data', 'plan')).toBe('value');
    now += 5_001;
    expect(cache.get('data', 'plan')).toBeNull();
    expect(cache.prune()).toBe(0);
    cache.close();
  });

  it('容量满时淘汰最久未命中的行', () => {
    let now = 10_000;
    const cache = new SqlitePlannerCache(tempFile(), {
      now: () => now,
      maxRows: 2,
    });
    cache.set('data', 'old', '1');
    now++;
    cache.set('data', 'new', '2');
    now++;
    cache.get('data', 'old');
    now++;
    cache.set('data', 'newest', '3');

    expect(cache.get('data', 'new')).toBeNull();
    expect(cache.get('data', 'old')).toBe('1');
    expect(cache.get('data', 'newest')).toBe('3');
    cache.close();
  });

  it('轮次前沿按数据作用域明文保存，并能在新实例中恢复', () => {
    const file = tempFile();
    const text = JSON.stringify({ version: 1, rounds: [[''.padEnd(4096, 'x')]] });
    const cache = new SqlitePlannerCache(file);
    cache.setFrontier('data-a', 'frontier-a', text);
    cache.close();

    const reopened = new SqlitePlannerCache(file);
    expect(reopened.getFrontier('data-a', 'frontier-a')).toBe(text);
    expect(reopened.getFrontier('data-b', 'frontier-a')).toBeNull();
    expect(reopened.getFrontier('data-a', 'frontier-b')).toBeNull();
    reopened.close();
  });

  it('轮次前沿按 TTL 过期并清理', () => {
    let now = 1_000;
    const cache = new SqlitePlannerCache(tempFile(), {
      now: () => now,
      ttlMs: 5_000,
    });
    cache.setFrontier('data', 'frontier', 'value');
    expect(cache.getFrontier('data', 'frontier')).toBe('value');
    now += 5_001;
    expect(cache.getFrontier('data', 'frontier')).toBeNull();
    expect(cache.prune()).toBe(0);
    cache.close();
  });

  it('轮次前沿容量满时按 LRU 淘汰', () => {
    let now = 10_000;
    const cache = new SqlitePlannerCache(tempFile(), {
      now: () => now,
      maxFrontierRows: 2,
    });
    cache.setFrontier('data', 'old', '1');
    now++;
    cache.setFrontier('data', 'new', '2');
    now++;
    cache.getFrontier('data', 'old');
    now++;
    cache.setFrontier('data', 'newest', '3');

    expect(cache.getFrontier('data', 'new')).toBeNull();
    expect(cache.getFrontier('data', 'old')).toBe('1');
    expect(cache.getFrontier('data', 'newest')).toBe('3');
    cache.close();
  });
});
