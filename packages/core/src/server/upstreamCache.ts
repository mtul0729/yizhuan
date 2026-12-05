/**
 * 上游只读增强的持久缓存：值按 namespace + key 存 JSON，读取时检查过期。
 * 它只服务余票 / 票价这类短生命周期数据，不替代时刻表快照。
 */
import type { Database } from 'bun:sqlite';
import { openSnapshotsDb } from './snapshotsDb';

export interface JsonCacheStore {
  get(namespace: string, key: string): unknown | null;
  set(namespace: string, key: string, value: unknown, ttlMs: number): void;
  delete(namespace: string, key: string): void;
}

export interface SqliteJsonCacheOptions {
  now?: () => number;
}

export class SqliteJsonCache implements JsonCacheStore {
  private readonly db: Database;
  private readonly ownsDb: boolean;
  private readonly now: () => number;

  constructor(dbOrPath: Database | string, options: SqliteJsonCacheOptions = {}) {
    if (typeof dbOrPath === 'string') {
      this.db = openSnapshotsDb(dbOrPath);
      this.ownsDb = true;
    } else {
      this.db = dbOrPath;
      this.ownsDb = false;
    }
    this.now = options.now || Date.now;
  }

  get(namespace: string, key: string): unknown | null {
    const row = this.db.query(
      'SELECT value, expires_at FROM upstream_cache WHERE namespace = ? AND key = ?',
    ).get(namespace, key) as { value: string; expires_at: number } | null;
    if (!row) return null;
    if (Number(row.expires_at) <= this.now()) {
      this.delete(namespace, key);
      return null;
    }
    try {
      return JSON.parse(String(row.value)) as unknown;
    } catch {
      this.delete(namespace, key);
      return null;
    }
  }

  set(namespace: string, key: string, value: unknown, ttlMs: number): void {
    const now = this.now();
    const expiresAt = now + Math.max(0, Math.floor(ttlMs));
    this.db.query('DELETE FROM upstream_cache WHERE expires_at <= ?').run(now);
    this.db.query(`
      INSERT INTO upstream_cache (namespace, key, value, fetched_at, expires_at)
      VALUES (?, ?, ?, ?, ?)
      ON CONFLICT(namespace, key) DO UPDATE SET
        value = excluded.value,
        fetched_at = excluded.fetched_at,
        expires_at = excluded.expires_at
    `).run(namespace, key, JSON.stringify(value), now, expiresAt);
  }

  delete(namespace: string, key: string): void {
    this.db.query(
      'DELETE FROM upstream_cache WHERE namespace = ? AND key = ?',
    ).run(namespace, key);
  }

  prune(): number {
    const result = this.db.query(
      'DELETE FROM upstream_cache WHERE expires_at <= ?',
    ).run(this.now());
    return Number(result.changes || 0);
  }

  close(): void {
    if (this.ownsDb) this.db.close();
  }
}
