/**
 * 按查询补全的观测仓库：只聚合计数，不保存每次查询的原始事件。
 *
 * 目标是回答“发现和校正到底有没有用”，为是否拆分
 * `train_schedule` / `train_stop` 提供数据；它不参与搜索，也不影响快照读取。
 */
import type { Database } from 'bun:sqlite';
import { isIsoDate } from '../datedSnapshots';
import { openSnapshotsDb } from './snapshotsDb';
import type { DiscoveryPlanEffectDelta } from './searchPortTypes';
export type { DiscoveryPlanEffectDelta } from './searchPortTypes';

export const DISCOVERY_AUDIT_SOURCE = '12306-station-board';

export interface DiscoveryAuditDelta {
  serviceDate: string;
  fromStation: string;
  toStation: string;
  source: string;
  cached: boolean;
  queried: number;
  candidates: number;
  missing: number;
  attempted: number;
  created: number;
  updated: number;
  unchanged: number;
  skipped: number;
  skipNoTrainNo?: number;
  skipNotInSequence?: number;
  skipSparseStops?: number;
  skipOther?: number;
  failed: number;
  requestFailed: boolean;
  budgetSkipped: number;
  remaining: number;
  /** ISO 时间；由调用方传入，便于测试与批量写入。 */
  at?: string;
}

export interface DiscoveryAuditRecord {
  serviceDate: string;
  fromStation: string;
  toStation: string;
  source: string;
  runs: number;
  cachedRuns: number;
  queried: number;
  candidates: number;
  missing: number;
  attempted: number;
  created: number;
  updated: number;
  unchanged: number;
  skipped: number;
  skipNoTrainNo: number;
  skipNotInSequence: number;
  skipSparseStops: number;
  skipOther: number;
  failed: number;
  requestFailures: number;
  budgetSkipped: number;
  lastRemaining: number;
  lastAt: string;
}

export interface DiscoveryPlanEffectRecord {
  serviceDate: string;
  fromStation: string;
  toStation: string;
  runs: number;
  plansBefore: number;
  plansAfter: number;
  plansAdded: number;
  improvedRuns: number;
  unchangedRuns: number;
  lastAt: string;
}

export interface DiscoveryStatsFilter {
  from?: string;
  to?: string;
  station?: string;
}

export interface DiscoveryStatsSink {
  record(delta: DiscoveryAuditDelta): boolean;
}

function count(value: number): number {
  return Math.max(0, Math.floor(Number.isFinite(value) ? value : 0));
}

function mapAuditRow(row: Record<string, unknown>): DiscoveryAuditRecord {
  return {
    serviceDate: String(row.service_date || ''),
    fromStation: String(row.from_station || ''),
    toStation: String(row.to_station || ''),
    source: String(row.source || ''),
    runs: Number(row.runs || 0),
    cachedRuns: Number(row.cached_runs || 0),
    queried: Number(row.queried || 0),
    candidates: Number(row.candidates || 0),
    missing: Number(row.missing || 0),
    attempted: Number(row.attempted || 0),
    created: Number(row.created || 0),
    updated: Number(row.updated || 0),
    unchanged: Number(row.unchanged || 0),
    skipped: Number(row.skipped || 0),
    skipNoTrainNo: Number(row.skip_no_train_no || 0),
    skipNotInSequence: Number(row.skip_not_in_sequence || 0),
    skipSparseStops: Number(row.skip_sparse_stops || 0),
    skipOther: Number(row.skip_other || 0),
    failed: Number(row.failed || 0),
    requestFailures: Number(row.request_failures || 0),
    budgetSkipped: Number(row.budget_skipped || 0),
    lastRemaining: Number(row.last_remaining || 0),
    lastAt: String(row.last_at || ''),
  };
}

function mapPlanEffectRow(row: Record<string, unknown>): DiscoveryPlanEffectRecord {
  return {
    serviceDate: String(row.service_date || ''),
    fromStation: String(row.from_station || ''),
    toStation: String(row.to_station || ''),
    runs: Number(row.runs || 0),
    plansBefore: Number(row.plans_before || 0),
    plansAfter: Number(row.plans_after || 0),
    plansAdded: Number(row.plans_added || 0),
    improvedRuns: Number(row.improved_runs || 0),
    unchangedRuns: Number(row.unchanged_runs || 0),
    lastAt: String(row.last_at || ''),
  };
}

export type DiscoverySkipReason =
  | 'noTrainNo'
  | 'notInSequence'
  | 'sparseStops'
  | 'other';

/** 把单趟同步的中文原因收敛成稳定统计桶；新原因先落入 other。 */
export function classifyDiscoverySkipReason(reason: string): DiscoverySkipReason {
  if (reason.includes('train_no')) return 'noTrainNo';
  if (reason.includes('不经过')) return 'notInSequence';
  if (reason.includes('明显少于本地')) return 'sparseStops';
  return 'other';
}

function whereClause(filter: DiscoveryStatsFilter): { sql: string; params: string[] } {
  const clauses: string[] = [];
  const params: string[] = [];
  if (filter.from !== undefined) {
    clauses.push('service_date >= ?');
    params.push(filter.from);
  }
  if (filter.to !== undefined) {
    clauses.push('service_date <= ?');
    params.push(filter.to);
  }
  if (filter.station !== undefined && filter.station.trim()) {
    clauses.push('(from_station = ? OR to_station = ?)');
    const station = filter.station.trim();
    params.push(station, station);
  }
  return {
    sql: clauses.length > 0 ? ' WHERE ' + clauses.join(' AND ') : '',
    params,
  };
}

function validFilter(filter: DiscoveryStatsFilter): boolean {
  if (filter.from !== undefined && !isIsoDate(filter.from)) return false;
  if (filter.to !== undefined && !isIsoDate(filter.to)) return false;
  return filter.from === undefined || filter.to === undefined || filter.from <= filter.to;
}

export class SqliteDiscoveryStatsStore implements DiscoveryStatsSink {
  private readonly db: Database;
  private readonly ownsDb: boolean;
  private readonly now: () => number;

  constructor(fileOrDb: string | Database, options: { now?: () => number } = {}) {
    if (typeof fileOrDb === 'string') {
      this.db = openSnapshotsDb(fileOrDb);
      this.ownsDb = true;
    } else {
      this.db = fileOrDb;
      this.ownsDb = false;
    }
    this.now = options.now || Date.now;
  }

  record(delta: DiscoveryAuditDelta): boolean {
    if (!isIsoDate(delta.serviceDate) || !delta.fromStation || !delta.toStation) return false;
    const at = delta.at || new Date(this.now()).toISOString();
    this.db.query(`
      INSERT INTO discovery_audit (
        service_date, from_station, to_station, source,
        runs, cached_runs, queried, candidates, missing, attempted,
        created, updated, unchanged, skipped,
        skip_no_train_no, skip_not_in_sequence, skip_sparse_stops, skip_other,
        failed, request_failures,
        budget_skipped, last_remaining, last_at
      ) VALUES (?, ?, ?, ?, 1, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
      ON CONFLICT(service_date, from_station, to_station, source) DO UPDATE SET
        runs = discovery_audit.runs + 1,
        cached_runs = discovery_audit.cached_runs + excluded.cached_runs,
        queried = discovery_audit.queried + excluded.queried,
        candidates = discovery_audit.candidates + excluded.candidates,
        missing = discovery_audit.missing + excluded.missing,
        attempted = discovery_audit.attempted + excluded.attempted,
        created = discovery_audit.created + excluded.created,
        updated = discovery_audit.updated + excluded.updated,
        unchanged = discovery_audit.unchanged + excluded.unchanged,
        skipped = discovery_audit.skipped + excluded.skipped,
        skip_no_train_no = discovery_audit.skip_no_train_no + excluded.skip_no_train_no,
        skip_not_in_sequence = discovery_audit.skip_not_in_sequence + excluded.skip_not_in_sequence,
        skip_sparse_stops = discovery_audit.skip_sparse_stops + excluded.skip_sparse_stops,
        skip_other = discovery_audit.skip_other + excluded.skip_other,
        failed = discovery_audit.failed + excluded.failed,
        request_failures = discovery_audit.request_failures + excluded.request_failures,
        budget_skipped = discovery_audit.budget_skipped + excluded.budget_skipped,
        last_remaining = excluded.last_remaining,
        last_at = excluded.last_at
    `).run(
      delta.serviceDate,
      delta.fromStation,
      delta.toStation,
      delta.source || DISCOVERY_AUDIT_SOURCE,
      delta.cached ? 1 : 0,
      count(delta.queried),
      count(delta.candidates),
      count(delta.missing),
      count(delta.attempted),
      count(delta.created),
      count(delta.updated),
      count(delta.unchanged),
      count(delta.skipped),
      count(delta.skipNoTrainNo || 0),
      count(delta.skipNotInSequence || 0),
      count(delta.skipSparseStops || 0),
      count(delta.skipOther || 0),
      count(delta.failed),
      delta.requestFailed ? 1 : 0,
      count(delta.budgetSkipped),
      count(delta.remaining),
      at,
    );
    return true;
  }

  recordPlanEffect(delta: DiscoveryPlanEffectDelta): boolean {
    if (!isIsoDate(delta.serviceDate) || !delta.fromStation || !delta.toStation) return false;
    const before = count(delta.plansBefore);
    const after = count(delta.plansAfter);
    const added = Math.max(0, after - before);
    const at = delta.at || new Date(this.now()).toISOString();
    this.db.query(`
      INSERT INTO discovery_plan_effect (
        service_date, from_station, to_station,
        runs, plans_before, plans_after, plans_added,
        improved_runs, unchanged_runs, last_at
      ) VALUES (?, ?, ?, 1, ?, ?, ?, ?, ?, ?)
      ON CONFLICT(service_date, from_station, to_station) DO UPDATE SET
        runs = discovery_plan_effect.runs + 1,
        plans_before = discovery_plan_effect.plans_before + excluded.plans_before,
        plans_after = discovery_plan_effect.plans_after + excluded.plans_after,
        plans_added = discovery_plan_effect.plans_added + excluded.plans_added,
        improved_runs = discovery_plan_effect.improved_runs + excluded.improved_runs,
        unchanged_runs = discovery_plan_effect.unchanged_runs + excluded.unchanged_runs,
        last_at = excluded.last_at
    `).run(
      delta.serviceDate,
      delta.fromStation,
      delta.toStation,
      before,
      after,
      added,
      added > 0 ? 1 : 0,
      added > 0 ? 0 : 1,
      at,
    );
    return true;
  }

  list(filter: DiscoveryStatsFilter = {}): DiscoveryAuditRecord[] {
    if (!validFilter(filter)) return [];
    const where = whereClause(filter);
    return this.db
      .query(`
        SELECT * FROM discovery_audit
        ${where.sql}
        ORDER BY service_date, from_station, to_station, source
      `)
      .all(...where.params)
      .map((row) => mapAuditRow(row as Record<string, unknown>));
  }

  listPlanEffects(filter: DiscoveryStatsFilter = {}): DiscoveryPlanEffectRecord[] {
    if (!validFilter(filter)) return [];
    const where = whereClause(filter);
    return this.db
      .query(`
        SELECT * FROM discovery_plan_effect
        ${where.sql}
        ORDER BY service_date, from_station, to_station
      `)
      .all(...where.params)
      .map((row) => mapPlanEffectRow(row as Record<string, unknown>));
  }

  close(): void {
    if (this.ownsDb) this.db.close();
  }
}
