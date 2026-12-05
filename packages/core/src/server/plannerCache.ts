/** 缓存目录内的规划候选池缓存；按数据指纹隔离，过期与容量双重清理。 */
import { Database } from 'bun:sqlite';
import { mkdirSync } from 'node:fs';
import path from 'node:path';
import type { PlannerResultCache } from '../plannerCache';
import type { PlannerFrontierCache } from '../plannerFrontier';

export const DEFAULT_PLANNER_CACHE_TTL_MS = 7 * 24 * 60 * 60 * 1000;
export const DEFAULT_PLANNER_CACHE_MAX_ROWS = 4000;
export const DEFAULT_FRONTIER_CACHE_MAX_ROWS = 24;
export const DEFAULT_FRONTIER_CACHE_MAX_BYTES = 16 * 1024 * 1024;
const PLANNER_CACHE_SCHEMA_VERSION = 3;

export interface SqlitePlannerCacheOptions {
  now?: () => number;
  ttlMs?: number;
  maxRows?: number;
  maxFrontierRows?: number;
  /** 单份前沿上限；超过后放弃写缓存。 */
  maxFrontierBytes?: number;
}

function ensurePlannerCacheSchema(db: Database): void {
  const versionRow = db.query('PRAGMA user_version').get() as
    { user_version?: number } | null;
  const previous = Number(versionRow?.user_version ?? 0);
  // v2 的前沿是 gzip BLOB；升级后统一改存明文 TEXT，旧缓存直接丢弃。
  if (previous > 0 && previous < PLANNER_CACHE_SCHEMA_VERSION) {
    db.exec('DROP TABLE IF EXISTS planner_frontier_cache');
  }
  db.exec(`
    CREATE TABLE IF NOT EXISTS planner_cache (
      data_key TEXT NOT NULL,
      plan_key TEXT NOT NULL,
      value TEXT NOT NULL,
      created_at INTEGER NOT NULL,
      last_hit_at INTEGER NOT NULL,
      expires_at INTEGER NOT NULL,
      PRIMARY KEY (data_key, plan_key)
    );
    CREATE INDEX IF NOT EXISTS planner_cache_expiry
      ON planner_cache (expires_at);
    CREATE INDEX IF NOT EXISTS planner_cache_hit
      ON planner_cache (last_hit_at);
    CREATE TABLE IF NOT EXISTS planner_frontier_cache (
      data_key TEXT NOT NULL,
      frontier_key TEXT NOT NULL,
      value TEXT NOT NULL,
      created_at INTEGER NOT NULL,
      last_hit_at INTEGER NOT NULL,
      expires_at INTEGER NOT NULL,
      PRIMARY KEY (data_key, frontier_key)
    );
    CREATE INDEX IF NOT EXISTS planner_frontier_cache_expiry
      ON planner_frontier_cache (expires_at);
    CREATE INDEX IF NOT EXISTS planner_frontier_cache_hit
      ON planner_frontier_cache (last_hit_at);
  `);
  db.exec('PRAGMA user_version = ' + PLANNER_CACHE_SCHEMA_VERSION);
}

function openPlannerCacheDb(file: string): Database {
  mkdirSync(path.dirname(file), { recursive: true });
  const db = new Database(file, { create: true });
  db.exec('PRAGMA journal_mode = WAL;');
  db.exec('PRAGMA busy_timeout = 3000;');
  ensurePlannerCacheSchema(db);
  return db;
}

export class SqlitePlannerCache implements PlannerResultCache, PlannerFrontierCache {
  private readonly db: Database;
  private readonly ownsDb: boolean;
  private readonly now: () => number;
  private readonly ttlMs: number;
  private readonly maxRows: number;
  private readonly maxFrontierRows: number;
  private readonly maxFrontierBytes: number;

  constructor(dbOrPath: Database | string, options: SqlitePlannerCacheOptions = {}) {
    if (typeof dbOrPath === 'string') {
      this.db = openPlannerCacheDb(dbOrPath);
      this.ownsDb = true;
    } else {
      this.db = dbOrPath;
      this.ownsDb = false;
      ensurePlannerCacheSchema(this.db);
    }
    this.now = options.now || Date.now;
    this.ttlMs = Math.max(1, Math.floor(options.ttlMs ?? DEFAULT_PLANNER_CACHE_TTL_MS));
    this.maxRows = Math.max(1, Math.floor(options.maxRows ?? DEFAULT_PLANNER_CACHE_MAX_ROWS));
    this.maxFrontierRows = Math.max(
      1,
      Math.floor(options.maxFrontierRows ?? DEFAULT_FRONTIER_CACHE_MAX_ROWS),
    );
    this.maxFrontierBytes = Math.max(
      1024,
      Math.floor(options.maxFrontierBytes ?? DEFAULT_FRONTIER_CACHE_MAX_BYTES),
    );
  }

  get(dataKey: string, key: string): string | null {
    const now = this.now();
    const row = this.db.query(
      'SELECT value, expires_at FROM planner_cache WHERE data_key = ? AND plan_key = ?',
    ).get(dataKey, key) as { value: string; expires_at: number } | null;
    if (!row) return null;
    if (Number(row.expires_at) <= now) {
      this.delete(dataKey, key);
      return null;
    }
    this.db.query(
      'UPDATE planner_cache SET last_hit_at = ? WHERE data_key = ? AND plan_key = ?',
    ).run(now, dataKey, key);
    return String(row.value);
  }

  set(dataKey: string, key: string, value: string): void {
    const now = this.now();
    const expiresAt = now + this.ttlMs;
    this.db.transaction(() => {
      this.db.query('DELETE FROM planner_cache WHERE expires_at <= ?').run(now);
      this.db.query(`
        INSERT INTO planner_cache (
          data_key, plan_key, value, created_at, last_hit_at, expires_at
        ) VALUES (?, ?, ?, ?, ?, ?)
        ON CONFLICT(data_key, plan_key) DO UPDATE SET
          value = excluded.value,
          last_hit_at = excluded.last_hit_at,
          expires_at = excluded.expires_at
      `).run(dataKey, key, value, now, now, expiresAt);
      const count = Number((this.db.query(
        'SELECT COUNT(*) AS count FROM planner_cache',
      ).get() as { count: number }).count);
      if (count > this.maxRows) {
        this.db.query(`
          DELETE FROM planner_cache
          WHERE rowid IN (
            SELECT rowid FROM planner_cache
            ORDER BY last_hit_at ASC, created_at ASC
            LIMIT ?
          )
        `).run(count - this.maxRows);
      }
    })();
  }

  delete(dataKey: string, key: string): void {
    this.db.query(
      'DELETE FROM planner_cache WHERE data_key = ? AND plan_key = ?',
    ).run(dataKey, key);
  }

  getFrontier(dataKey: string, key: string): string | null {
    const now = this.now();
    const row = this.db.query(
      'SELECT value, expires_at FROM planner_frontier_cache WHERE data_key = ? AND frontier_key = ?',
    ).get(dataKey, key) as { value: unknown; expires_at: number } | null;
    if (!row) return null;
    if (Number(row.expires_at) <= now) {
      this.deleteFrontier(dataKey, key);
      return null;
    }
    if (typeof row.value !== 'string') {
      this.deleteFrontier(dataKey, key);
      return null;
    }
    this.db.query(
      'UPDATE planner_frontier_cache SET last_hit_at = ? WHERE data_key = ? AND frontier_key = ?',
    ).run(now, dataKey, key);
    return row.value;
  }

  setFrontier(dataKey: string, key: string, value: string): void {
    const bytes = Buffer.byteLength(value, 'utf8');
    if (bytes > this.maxFrontierBytes) return;
    const now = this.now();
    const expiresAt = now + this.ttlMs;
    this.db.transaction(() => {
      this.db.query('DELETE FROM planner_frontier_cache WHERE expires_at <= ?').run(now);
      this.db.query(`
        INSERT INTO planner_frontier_cache (
          data_key, frontier_key, value, created_at, last_hit_at, expires_at
        ) VALUES (?, ?, ?, ?, ?, ?)
        ON CONFLICT(data_key, frontier_key) DO UPDATE SET
          value = excluded.value,
          last_hit_at = excluded.last_hit_at,
          expires_at = excluded.expires_at
      `).run(dataKey, key, value, now, now, expiresAt);

      const count = Number((this.db.query(
        'SELECT COUNT(*) AS count FROM planner_frontier_cache',
      ).get() as { count: number }).count);
      if (count > this.maxFrontierRows) {
        this.db.query(`
          DELETE FROM planner_frontier_cache
          WHERE rowid IN (
            SELECT rowid FROM planner_frontier_cache
            ORDER BY last_hit_at ASC, created_at ASC
            LIMIT ?
          )
        `).run(count - this.maxFrontierRows);
      }
    })();
  }

  deleteFrontier(dataKey: string, key: string): void {
    this.db.query(
      'DELETE FROM planner_frontier_cache WHERE data_key = ? AND frontier_key = ?',
    ).run(dataKey, key);
  }

  prune(): number {
    const now = this.now();
    const plans = this.db.query(
      'DELETE FROM planner_cache WHERE expires_at <= ?',
    ).run(now);
    const frontiers = this.db.query(
      'DELETE FROM planner_frontier_cache WHERE expires_at <= ?',
    ).run(now);
    return Number(plans.changes || 0) + Number(frontiers.changes || 0);
  }

  close(): void {
    if (this.ownsDb) this.db.close();
  }
}
