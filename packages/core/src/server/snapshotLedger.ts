/**
 * 按需同步账本：SQLite 只记录“哪天同步过、下次什么时候可以再试、失败原因”。
 * 快照正文与账本共用 `snapshots.db`，但分属两张独立的表。
 */
import { Database } from 'bun:sqlite';
import { addDaysIso, daysBetweenIso } from '../datedSnapshots';
import { openSnapshotsDb } from './snapshotsDb';
import type {
  ServiceDayStatus,
  SnapshotPlanEntry,
  SnapshotPlanState,
  SnapshotWindow,
} from './searchPortTypes';

export type {
  ServiceDayStatus,
  SnapshotPlanEntry,
  SnapshotPlanState,
  SnapshotWindow,
} from './searchPortTypes';

export type RefreshJobState = 'pending' | 'running' | 'done' | 'failed';

export interface ServiceDayRow {
  serviceDate: string;
  status: ServiceDayStatus;
  source: string;
  dataVersion: string;
  trainCount: number;
  fetchedAt: string;
  error: string;
}

export interface RefreshJobRow {
  serviceDate: string;
  state: RefreshJobState;
  priority: number;
  attempts: number;
  lastError: string;
  notBefore: number;
  createdAt: string;
  startedAt: string;
  finishedAt: string;
}

export const DEFAULT_SNAPSHOT_TTL_MS = 10 * 60 * 1000;
export const DEFAULT_SNAPSHOT_MAX_ATTEMPTS = 5;

const JOB_KIND = 'service-day';
const RETRY_DELAYS_MS = [2, 8, 30, 120].map((minutes) => minutes * 60 * 1000);
const NOT_ON_SALE_DELAY_MS = 6 * 60 * 60 * 1000;
const VALIDATION_DELAY_MS = 24 * 60 * 60 * 1000;

/** 失败后的下一次可尝试时间；调用方只负责把它写进任务。 */
export function retryDelayMs(status: ServiceDayStatus, attempts: number): number {
  if (status === 'not-on-sale') return NOT_ON_SALE_DELAY_MS;
  if (status === 'invalid') return VALIDATION_DELAY_MS;
  const index = Math.min(Math.max(attempts, 1) - 1, RETRY_DELAYS_MS.length - 1);
  return RETRY_DELAYS_MS[index];
}

/** 刷新窗口：乘车日前两天（跨两夜的车）到乘车日 + 到达日上限。 */
export function snapshotWindow(travelDate: string, days: number): SnapshotWindow {
  const horizon = Math.max(0, Math.floor(days));
  const start = addDaysIso(travelDate, -2);
  const end = addDaysIso(travelDate, horizon);
  const dates: string[] = [];
  const total = daysBetweenIso(start, end);
  for (let i = 0; i <= total; i++) dates.push(addDaysIso(start, i));
  return { travelDate, start, end, days: horizon, dates };
}

function isFresh(row: ServiceDayRow | null, nowMs: number, ttlMs: number): boolean {
  if (!row || row.status !== 'ok' || !row.fetchedAt) return false;
  const fetched = Date.parse(row.fetchedAt);
  return Number.isFinite(fetched) && nowMs - fetched < ttlMs;
}

export function planSnapshotDates(
  window: SnapshotWindow,
  days: ReadonlyMap<string, ServiceDayRow>,
  jobs: ReadonlyMap<string, RefreshJobRow>,
  hasFile: (serviceDate: string) => boolean,
  nowMs: number,
  ttlMs: number = DEFAULT_SNAPSHOT_TTL_MS,
): SnapshotPlanEntry[] {
  const result: SnapshotPlanEntry[] = [];
  for (let i = 0; i < window.dates.length; i++) {
    const serviceDate = window.dates[i];
    const day = days.get(serviceDate) || null;
    const job = jobs.get(serviceDate) || null;
    const exists = hasFile(serviceDate);
    let state: SnapshotPlanState;
    if (isFresh(day, nowMs, ttlMs) && exists) {
      state = 'fresh';
    } else if (job && job.notBefore > nowMs && (job.state === 'pending' || job.state === 'failed')) {
      state = 'blocked';
    } else if (exists || day) {
      state = 'stale';
    } else {
      state = 'missing';
    }
    result.push({
      serviceDate,
      state,
      trainCount: day?.trainCount || 0,
      fetchedAt: day?.fetchedAt || '',
      attempts: job?.attempts || 0,
      notBefore: job?.notBefore || 0,
      error: day?.error || job?.lastError || '',
    });
  }
  return result;
}

function mapDay(row: Record<string, unknown> | null): ServiceDayRow | null {
  if (!row) return null;
  return {
    serviceDate: String(row.service_date || ''),
    status: String(row.status || 'upstream-error') as ServiceDayStatus,
    source: String(row.source || ''),
    dataVersion: String(row.data_version || ''),
    trainCount: Number(row.train_count || 0),
    fetchedAt: String(row.fetched_at || ''),
    error: String(row.error || ''),
  };
}

function mapJob(row: Record<string, unknown> | null): RefreshJobRow | null {
  if (!row) return null;
  return {
    serviceDate: String(row.service_date || ''),
    state: String(row.state || 'pending') as RefreshJobState,
    priority: Number(row.priority || 0),
    attempts: Number(row.attempts || 0),
    lastError: String(row.last_error || ''),
    notBefore: Number(row.not_before || 0),
    createdAt: String(row.created_at || ''),
    startedAt: String(row.started_at || ''),
    finishedAt: String(row.finished_at || ''),
  };
}

export class SnapshotLedger {
  private readonly db: Database;
  private readonly ownsDb: boolean;

  constructor(fileOrDb: string | Database) {
    if (typeof fileOrDb === 'string') {
      this.db = openSnapshotsDb(fileOrDb);
      this.ownsDb = true;
    } else {
      this.db = fileOrDb;
      this.ownsDb = false;
    }
  }

  getDay(serviceDate: string): ServiceDayRow | null {
    return mapDay(
      this.db.query('SELECT * FROM service_day WHERE service_date = ?').get(serviceDate) as
        Record<string, unknown> | null,
    );
  }

  listDays(): ServiceDayRow[] {
    return this.db
      .query('SELECT * FROM service_day ORDER BY service_date')
      .all()
      .map((row) => mapDay(row as Record<string, unknown>) as ServiceDayRow);
  }

  saveDay(row: ServiceDayRow): void {
    this.db
      .query(`
        INSERT INTO service_day
          (service_date, status, source, data_version, train_count, fetched_at, error)
        VALUES (?, ?, ?, ?, ?, ?, ?)
        ON CONFLICT(service_date) DO UPDATE SET
          status = excluded.status,
          source = excluded.source,
          data_version = excluded.data_version,
          train_count = excluded.train_count,
          fetched_at = excluded.fetched_at,
          error = excluded.error
      `)
      .run(
        row.serviceDate,
        row.status,
        row.source,
        row.dataVersion,
        row.trainCount,
        row.fetchedAt,
        row.error,
      );
  }

  /**
   * 一个服务日同步成功后，账本的两行必须同时可见：
   * 否则会出现“快照已换、账本仍显示旧车次”或任务永远停在 running。
   */
  recordDaySuccess(row: ServiceDayRow, nowMs: number): void {
    this.db.transaction(() => {
      this.saveDay(row);
      this.finishJob(row.serviceDate, nowMs);
    })();
  }

  /** 失败时同样把“当日状态 + 重试计划”作为一个事务提交。 */
  recordDayFailure(
    row: ServiceDayRow,
    message: string,
    nowMs: number,
    maxAttempts: number = DEFAULT_SNAPSHOT_MAX_ATTEMPTS,
  ): RefreshJobRow {
    this.db.transaction(() => {
      this.saveDay(row);
      this.failJob(row.serviceDate, row.status, message, nowMs, maxAttempts);
    })();
    return this.getJob(row.serviceDate) as RefreshJobRow;
  }

  getJob(serviceDate: string): RefreshJobRow | null {
    return mapJob(
      this.db
        .query('SELECT * FROM refresh_job WHERE kind = ? AND key = ?')
        .get(JOB_KIND, serviceDate) as Record<string, unknown> | null,
    );
  }

  listJobs(): RefreshJobRow[] {
    return this.db
      .query('SELECT * FROM refresh_job WHERE kind = ? ORDER BY service_date')
      .all(JOB_KIND)
      .map((row) => mapJob(row as Record<string, unknown>) as RefreshJobRow);
  }

  /**
   * 删除保留窗口之外的账本行；keepDates 里的日期即使越界也保留。
   * 快照正文由调用方同步删除，账本只跟随实际保留的日期。
   */
  pruneOutside(from: string, to: string, keepDates: ReadonlySet<string> = new Set()): number {
    const outside = (serviceDate: string): boolean =>
      (serviceDate < from || serviceDate > to) && !keepDates.has(serviceDate);
    const dropDay = this.db.query('DELETE FROM service_day WHERE service_date = ?');
    const dropJob = this.db.query('DELETE FROM refresh_job WHERE kind = ? AND key = ?');
    let removed = 0;
    for (const day of this.listDays()) {
      if (!outside(day.serviceDate)) continue;
      removed += Number(dropDay.run(day.serviceDate).changes);
    }
    for (const job of this.listJobs()) {
      if (!outside(job.serviceDate)) continue;
      removed += Number(dropJob.run(JOB_KIND, job.serviceDate).changes);
    }
    return removed;
  }

  /**
   * 入队。默认不重复入队退避期内的任务；force 只绕过退避，不抢占 running。
   */
  enqueue(serviceDate: string, priority: number, nowMs: number, force = false): boolean {
    const existing = this.getJob(serviceDate);
    if (existing && (existing.state === 'running' ||
      (!force && existing.state === 'pending' && existing.notBefore > nowMs))) {
      return false;
    }
    this.db
      .query(`
        INSERT INTO refresh_job
          (kind, key, service_date, state, priority, attempts, not_before, created_at)
        VALUES (?, ?, ?, 'pending', ?, 0, 0, ?)
        ON CONFLICT(kind, key) DO UPDATE SET
          state = 'pending',
          priority = excluded.priority,
          not_before = 0,
          last_error = '',
          started_at = '',
          finished_at = ''
      `)
      .run(JOB_KIND, serviceDate, serviceDate, priority, new Date(nowMs).toISOString());
    return true;
  }

  /** 取出到期任务并标记 running；同一进程内不会重复领取。 */
  claimDue(limit: number, nowMs: number): RefreshJobRow[] {
    if (limit <= 0) return [];
    const rows = this.db
      .query(`
        SELECT * FROM refresh_job
        WHERE kind = ? AND state = 'pending' AND not_before <= ?
        ORDER BY priority DESC, service_date DESC
        LIMIT ?
      `)
      .all(JOB_KIND, nowMs, Math.floor(limit))
      .map((row) => mapJob(row as Record<string, unknown>) as RefreshJobRow);
    const mark = this.db.query(`
      UPDATE refresh_job SET state = 'running', started_at = ?
      WHERE kind = ? AND key = ? AND state = 'pending'
    `);
    const startedAt = new Date(nowMs).toISOString();
    for (let i = 0; i < rows.length; i++) mark.run(startedAt, JOB_KIND, rows[i].serviceDate);
    return rows;
  }

  finishJob(serviceDate: string, nowMs: number): void {
    this.db
      .query(`
        UPDATE refresh_job
        SET state = 'done', finished_at = ?, not_before = 0, last_error = ''
        WHERE kind = ? AND key = ?
      `)
      .run(new Date(nowMs).toISOString(), JOB_KIND, serviceDate);
  }

  failJob(
    serviceDate: string,
    status: ServiceDayStatus,
    message: string,
    nowMs: number,
    maxAttempts: number = DEFAULT_SNAPSHOT_MAX_ATTEMPTS,
  ): RefreshJobRow {
    const current = this.getJob(serviceDate);
    const attempts = (current?.attempts || 0) + 1;
    const state: RefreshJobState = attempts >= maxAttempts ? 'failed' : 'pending';
    const notBefore = nowMs + retryDelayMs(status, attempts);
    this.db
      .query(`
        UPDATE refresh_job
        SET state = ?, attempts = ?, last_error = ?, not_before = ?, finished_at = ?
        WHERE kind = ? AND key = ?
      `)
      .run(
        state,
        attempts,
        message,
        notBefore,
        new Date(nowMs).toISOString(),
        JOB_KIND,
        serviceDate,
      );
    return this.getJob(serviceDate) as RefreshJobRow;
  }

  close(): void {
    if (this.ownsDb) this.db.close();
  }
}
