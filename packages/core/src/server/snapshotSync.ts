/**
 * 按需同步：查询只读已有快照；缺少或过期时才按服务日物化新快照。
 *
 * 一次 `syncWindow` 会：
 * 1. 计算 `[travelDate-2, travelDate+days]` 的服务日窗口；
 * 2. 用 SQLite 账本判断哪些日期缺数据、过期或被退避挡住；
 * 3. 入队并只执行预算内的任务；
 * 4. 失败的日期保留已有快照，并记录下次可重试时间。
 */
import type { Database } from 'bun:sqlite';
import type { PlatformBridge } from '../bridge';
import { addDaysIso, daysBetweenIso, isIsoDate } from '../datedSnapshots';
import { isoDate } from '../text';
import { LuLuTongUpdater } from '../luLuTong';
import { ServiceCalendar } from '../serviceCalendar';
import type { ServiceStatusCoverage } from '../serviceStatus';
import type { SnapshotMeta } from '../snapshotSource';
import type { UpdateOutcome } from '../types';
import { importStationCodesFromRuntime, SqliteIdentityStore } from './identityStore';
import { SqliteServiceStatusStore } from './serviceStatusStore';
import { StagedSnapshotCommit } from './snapshotCommit';
import { SqliteSnapshotStore } from './snapshotStore';
import { openSnapshotsDb } from './snapshotsDb';
import {
  DEFAULT_SNAPSHOT_MAX_ATTEMPTS,
  DEFAULT_SNAPSHOT_TTL_MS,
  SnapshotLedger,
  planSnapshotDates,
  snapshotWindow,
  type RefreshJobRow,
  type ServiceDayRow,
  type ServiceDayStatus,
  type SnapshotPlanEntry,
  type SnapshotWindow,
} from './snapshotLedger';
import type {
  SnapshotRefreshFailure,
  SnapshotSyncReport,
} from './searchPortTypes';

export interface SnapshotSynchronizerOptions {
  bridge: PlatformBridge;
  dataDir: string;
  cacheDir: string;
  /** 数据库路径；与 `db` 二选一，提供 `db` 时直接复用已有连接。 */
  ledgerPath?: string;
  /** 已打开的快照连接；传入后同步器不拥有、也不关闭该连接。 */
  db?: Database;
  /** 同步时是否向 12306 补录临客；默认关闭，避免按日期同步放大成大量请求。 */
  includeTemp?: boolean;
  ttlMs?: number;
  maxAttempts?: number;
  /** 每次同步后为已核验车次补 train_no 的前缀请求总预算；0 关闭。 */
  identityBudget?: number;
  log?: (line: string) => void;
  now?: () => number;
  /** 测试注入：给定服务日生成快照；默认调用路路通更新器的 snapshot 模式。 */
  materialize?: (serviceDate: string) => Promise<UpdateOutcome>;
}

export interface SnapshotPlanResult extends SnapshotWindow {
  entries: SnapshotPlanEntry[];
}

export type {
  SnapshotRefreshFailure,
  SnapshotSyncReport,
} from './searchPortTypes';

export interface SnapshotInventory {
  snapshots: Array<{ serviceDate: string; trainCount: number; revision: number }>;
  days: ServiceDayRow[];
  jobs: RefreshJobRow[];
  /** 逐车状态是稀疏数据，单列出来避免把 service_day.status=ok 当成全量覆盖。 */
  serviceStatus: ServiceStatusCoverage[];
  /** 稳定身份覆盖：站码长期保留，车次 `train_no` 按服务日逐步补齐。 */
  identity: {
    stationCodes: number;
    trains: Array<{ serviceDate: string; count: number }>;
  };
}

export interface SnapshotRetentionOptions {
  /** 保留今天之前几天的服务日，默认 3。 */
  keepPastDays?: number;
  /** 保留今天之后几天；省略时不清理未来日期，避免删掉长期不再刷新的远期快照。 */
  keepFutureDays?: number;
  /** 无论如何至少保留最新的几份快照，默认 1。 */
  keepMinSnapshots?: number;
  /** 参考日期；默认当前本地日期。 */
  today?: string;
}

export interface SnapshotPruneReport {
  today: string;
  keepFrom: string;
  keepTo: string;
  removed: string[];
  ledgerRows: number;
  serviceStatusRows: number;
  identityRows: number;
}

function statusForFailure(outcome: UpdateOutcome): ServiceDayStatus {
  if (outcome.failure === 'no-service') return 'not-on-sale';
  if (outcome.failure === 'validation') return 'invalid';
  return 'upstream-error';
}

function localDate(serviceDate: string): Date {
  const parts = serviceDate.split('-');
  return new Date(Number(parts[0]), Number(parts[1]) - 1, Number(parts[2]));
}

export class SnapshotSynchronizer {
  private readonly db: Database;
  private readonly ownsDb: boolean;
  private readonly bridge: PlatformBridge;
  private readonly dataDir: string;
  private readonly cacheDir: string;
  private readonly includeTemp: boolean;
  private readonly ttlMs: number;
  private readonly maxAttempts: number;
  private readonly identityBudget: number;
  private readonly log: (line: string) => void;
  private readonly now: () => number;
  private readonly customMaterialize?: (serviceDate: string) => Promise<UpdateOutcome>;
  private readonly store: SqliteSnapshotStore;
  private readonly ledger: SnapshotLedger;
  private readonly identity: SqliteIdentityStore;
  private readonly serviceStatus: SqliteServiceStatusStore;

  constructor(options: SnapshotSynchronizerOptions) {
    this.bridge = options.bridge;
    this.dataDir = options.dataDir;
    this.cacheDir = options.cacheDir;
    this.includeTemp = options.includeTemp === true;
    this.ttlMs = options.ttlMs ?? DEFAULT_SNAPSHOT_TTL_MS;
    this.maxAttempts = options.maxAttempts ?? DEFAULT_SNAPSHOT_MAX_ATTEMPTS;
    this.identityBudget = Math.max(0, Math.floor(options.identityBudget ?? 8));
    this.log = options.log || (() => undefined);
    this.now = options.now || (() => Date.now());
    this.customMaterialize = options.materialize;
    // 快照正文、状态、身份与账本共用一个连接，提交才能落在同一个事务里。
    if (options.db) {
      this.db = options.db;
      this.ownsDb = false;
    } else if (options.ledgerPath) {
      this.db = openSnapshotsDb(options.ledgerPath);
      this.ownsDb = true;
    } else {
      throw new Error('SnapshotSynchronizer 需要 ledgerPath 或 db');
    }
    this.store = new SqliteSnapshotStore(this.db);
    this.ledger = new SnapshotLedger(this.db);
    this.identity = new SqliteIdentityStore(this.db);
    this.serviceStatus = new SqliteServiceStatusStore(this.db);
  }

  /** 只读盘点：不触发网络，也不入队。 */
  async plan(travelDate: string, days: number): Promise<SnapshotPlanResult> {
    if (!isIsoDate(travelDate)) throw new Error('乘车日期不合法：' + travelDate);
    const window = snapshotWindow(travelDate, days);
    return { ...window, entries: await this.planEntries(window) };
  }

  /** 入队窗口内缺少或过期的服务日；force 时整窗重抓，但仍不抢占 running。 */
  async enqueue(
    travelDate: string,
    days: number,
    force = false,
  ): Promise<SnapshotPlanResult> {
    const window = snapshotWindow(travelDate, days);
    const entries = await this.planEntries(window);
    const nowMs = this.now();
    for (let i = 0; i < entries.length; i++) {
      const entry = entries[i];
      if (!force && entry.state !== 'missing' && entry.state !== 'stale') continue;
      const distance = Math.abs(daysBetweenIso(travelDate, entry.serviceDate));
      this.ledger.enqueue(entry.serviceDate, 100 - distance * 10, nowMs, force);
    }
    return { ...window, entries: await this.planEntries(window, force) };
  }

  /** 执行最多 budget 个到期任务；网络失败只记录，不抛给查询路径。 */
  async run(budget: number): Promise<{
    refreshed: string[];
    failed: SnapshotRefreshFailure[];
    skipped: string[];
    identities: number;
  }> {
    const limit = Math.max(0, Math.floor(budget));
    const jobs = this.ledger.claimDue(limit, this.now());
    const refreshed: string[] = [];
    const failed: SnapshotRefreshFailure[] = [];
    const skipped: string[] = [];
    for (let i = 0; i < jobs.length; i++) {
      const serviceDate = jobs[i].serviceDate;
      const staged = this.customMaterialize
        ? null
        : new StagedSnapshotCommit({
          db: this.db,
          serviceDate,
          store: this.store,
          status: this.serviceStatus,
          identity: this.identity,
        });
      let outcome: UpdateOutcome;
      try {
        outcome = staged
          ? await this.materializeStaged(serviceDate, staged)
          : await this.customMaterialize!(serviceDate);
      } catch (error) {
        outcome = {
          success: false,
          message: error instanceof Error ? error.message : String(error),
          trainCount: 0,
          stationCount: 0,
          newStations: 0,
          tempTrains: 0,
          version: '',
          serviceDate,
          failure: 'unknown',
        };
      }
      const nowMs = this.now();
      let stored: SnapshotMeta | null = null;
      if (outcome.success && staged && !staged.hasSnapshot) {
        outcome = { ...outcome, success: false, message: '更新器返回成功但没有生成日期快照', failure: 'validation' };
      } else if (outcome.success && !staged) {
        stored = this.store.read(serviceDate);
        if (!stored) {
          outcome = { ...outcome, success: false, message: '更新器返回成功但没有生成日期快照', failure: 'validation' };
        }
      }
      if (outcome.success) {
        const row: ServiceDayRow = {
          serviceDate,
          status: 'ok',
          source: 'lulutong',
          dataVersion: stored?.dataVersion || outcome.version,
          trainCount: stored?.trainCount || outcome.trainCount,
          // 账本的取数时间使用同步器时钟，便于 TTL 与测试注入保持一致。
          fetchedAt: new Date(nowMs).toISOString(),
          error: '',
        };
        try {
          if (staged) {
            stored = staged.commit(this.ledger, row, nowMs);
          } else {
            // 账本以数据库中的快照行为准，避免更新器返回值与落库内容不一致。
            this.ledger.recordDaySuccess(row, nowMs);
          }
        } catch (error) {
          outcome = {
            ...outcome,
            success: false,
            message: '写入快照事务失败：' +
              (error instanceof Error ? error.message : String(error)),
            failure: 'unknown',
          };
        }
      }
      if (outcome.success) {
        refreshed.push(serviceDate);
        this.log(
          '按需同步完成 ' + serviceDate + '：' +
          (stored?.trainCount || outcome.trainCount) + ' 趟' +
          (stored?.revision ? '（rev ' + stored.revision + '）' : ''),
        );
        continue;
      }
      const status = statusForFailure(outcome);
      const message = outcome.message || '同步失败';
      this.ledger.recordDayFailure({
        serviceDate,
        status,
        source: 'lulutong',
        dataVersion: outcome.version,
        trainCount: outcome.trainCount,
        fetchedAt: '',
        error: message,
      }, message, nowMs, this.maxAttempts);
      failed.push({ serviceDate, status, message });
      this.log('按需同步失败 ' + serviceDate + '（' + status + '）：' + message);
    }
    if (limit === 0) skipped.push('budget=0');
    try {
      await importStationCodesFromRuntime(
        this.bridge,
        this.cacheDir,
        this.identity,
        this.now(),
      );
    } catch (error) {
      this.log(
        '站码导入失败（不影响查询）：' +
        (error instanceof Error ? error.message : String(error)),
      );
    }
    const identities = await this.fillIdentities(refreshed);
    return { refreshed, failed, skipped, identities };
  }

  private materializeStaged(
    serviceDate: string,
    staged: StagedSnapshotCommit,
  ): Promise<UpdateOutcome> {
    const updater = new LuLuTongUpdater(
      this.bridge,
      this.dataDir,
      this.cacheDir,
      this.log,
      {
        writer: staged.writer,
        source: this.store,
        identityWriter: staged.identityWriter,
        statusWriter: staged.statusWriter,
      },
    );
    return updater.update(localDate(serviceDate), this.includeTemp, false, this.log, 'snapshot');
  }

  /** 同步完成后，为这些服务日里已经核验过的车次补 `train_no`，不枚举全国。 */
  private async fillIdentities(serviceDates: string[]): Promise<number> {
    if (this.identityBudget <= 0 || serviceDates.length === 0) return 0;
    let remaining = this.identityBudget;
    let written = 0;
    for (const serviceDate of serviceDates) {
      if (remaining <= 0) break;
      const codes = this.serviceStatus.codes(serviceDate);
      if (codes.length === 0) continue;
      const existing = await this.identity.readManyTrains(codes, serviceDate);
      const missing = codes.filter((code) => !existing.has(code));
      if (missing.length === 0) continue;
      let used = 0;
      const found = await ServiceCalendar.fetchTrainNumbers(
        missing,
        localDate(serviceDate),
        this.bridge,
        {
          budget: remaining,
          log: this.log,
          onQuery: () => { used++; },
        },
      );
      remaining -= used;
      if (found.size === 0) continue;
      const snapshot = this.store.read(serviceDate);
      const checkedAt = this.now();
      written += await this.identity.writeTrains(
        Array.from(found.entries()).map(([trainCode, trainNo]) => ({
          trainCode,
          serviceDate,
          trainNo,
          snapshotRevision: snapshot?.revision ?? 0,
          checkedAt,
          source: '12306-search',
        })),
      );
    }
    if (written > 0) this.log('已补 ' + written + ' 趟车次身份（train_no）');
    return written;
  }

  /** 一次完整的“盘点 → 入队 → 有限刷新 → 重新盘点”。 */
  async syncWindow(
    travelDate: string,
    days: number,
    budget: number,
    force = false,
  ): Promise<SnapshotSyncReport> {
    const planned = await this.enqueue(travelDate, days, force);
    const before = planned.entries;
    const run = await this.run(budget);
    const entries = await this.planEntries(planned, force);
    const skipped = (force ? [] : before
      .filter((entry) => entry.state === 'fresh' || entry.state === 'blocked')
      .map((entry) => entry.serviceDate)).concat(run.skipped);
    return {
      travelDate,
      window: planned,
      budget: Math.max(0, Math.floor(budget)),
      refreshed: run.refreshed,
      failed: run.failed,
      skipped,
      remaining: entries.filter((entry) => entry.state !== 'fresh').length,
      identities: run.identities,
      entries,
    };
  }

  async inventory(): Promise<SnapshotInventory> {
    const listed = this.store.list();
    const serviceStatus: ServiceStatusCoverage[] =
      listed.map((entry) => this.serviceStatus.coverage(entry.serviceDate));
    return {
      snapshots: listed.map((entry) => ({
        serviceDate: entry.serviceDate,
        trainCount: entry.trainCount,
        revision: entry.revision || 0,
      })),
      days: this.ledger.listDays(),
      jobs: this.ledger.listJobs(),
      serviceStatus,
      identity: {
        stationCodes: this.identity.stationCount(),
        trains: listed.map((entry) => ({
          serviceDate: entry.serviceDate,
          count: this.identity.trainCount(entry.serviceDate),
        })),
      },
    };
  }

  /**
   * 删除保留窗口之外的日期快照与账本行。
   *
   * 默认只清理 3 天前的过去快照，未来日期全保留：远期快照可能很多天都不会
   * 再刷新，删掉只能重新联网抓取。无论窗口如何设置，都至少保留最新 1 份。
   */
  async prune(options: SnapshotRetentionOptions = {}): Promise<SnapshotPruneReport> {
    const today = options.today && isIsoDate(options.today)
      ? options.today
      : isoDate(new Date(this.now()));
    const past = Math.max(0, Math.floor(options.keepPastDays ?? 3));
    const future = options.keepFutureDays === undefined
      ? null
      : Math.max(0, Math.floor(options.keepFutureDays));
    const keepMin = Math.max(1, Math.floor(options.keepMinSnapshots ?? 1));
    const keepFrom = addDaysIso(today, -past);
    const keepTo = future === null ? '9999-12-31' : addDaysIso(today, future);
    const entries = this.store.list();
    const protectedDates = new Set(
      entries.slice(Math.max(0, entries.length - keepMin)).map((entry) => entry.serviceDate),
    );
    const removed: string[] = [];
    for (let i = 0; i < entries.length; i++) {
      const serviceDate = entries[i].serviceDate;
      if (serviceDate >= keepFrom && serviceDate <= keepTo) continue;
      if (protectedDates.has(serviceDate)) continue;
      this.store.remove(serviceDate);
      removed.push(serviceDate);
    }
    const ledgerRows = this.ledger.pruneOutside(keepFrom, keepTo, protectedDates);
    const serviceStatusRows = this.serviceStatus.prune(
      this.now() - 7 * 24 * 60 * 60 * 1000,
    );
    const identityRows = this.identity.removeTrains(removed);
    if (removed.length > 0) {
      this.log('已清理 ' + removed.length + ' 份过期快照：' + removed.join('、'));
    }
    if (serviceStatusRows > 0) {
      this.log('已清理 ' + serviceStatusRows + ' 条过期逐车开行状态');
    }
    if (identityRows > 0) {
      this.log('已清理 ' + identityRows + ' 条过期车次身份');
    }
    return {
      today,
      keepFrom,
      keepTo,
      removed,
      ledgerRows,
      serviceStatusRows,
      identityRows,
    };
  }

  close(): void {
    if (this.ownsDb) this.db.close();
  }

  private async planEntries(
    window: SnapshotWindow,
    force = false,
  ): Promise<SnapshotPlanEntry[]> {
    const dayMap = new Map<string, ServiceDayRow>();
    const days = this.ledger.listDays();
    for (let i = 0; i < days.length; i++) dayMap.set(days[i].serviceDate, days[i]);
    const jobMap = new Map<string, RefreshJobRow>();
    const jobs = this.ledger.listJobs();
    for (let i = 0; i < jobs.length; i++) jobMap.set(jobs[i].serviceDate, jobs[i]);
    const files = new Set(this.store.list().map((entry) => entry.serviceDate));
    const entries = planSnapshotDates(
      window,
      dayMap,
      jobMap,
      (serviceDate) => files.has(serviceDate),
      this.now(),
      this.ttlMs,
    );
    if (force) {
      for (let i = 0; i < entries.length; i++) {
        const job = jobMap.get(entries[i].serviceDate);
        if (job && (job.state === 'pending' || job.state === 'running')) {
          entries[i].state = 'stale';
        }
      }
    }
    return entries;
  }
}
